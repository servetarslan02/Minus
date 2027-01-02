use super::*;

#[test]
fn report_shows_only_what_minus_can_update() {
    let raw = json!({
        "ok": true,
        "engine": { "status": "current", "installed": { "version": "0.1.97" }, "offered": { "version": "0.1.97" }, "download_bytes": 680 },
        "shape_engines": [{ "shape": "q4_lite", "component": "strata-q4-lite", "title": "Qwen4-35B-A3B", "status": "available",
            "installed": "0.1.99", "offered": "0.1.100", "download_bytes": 708 }],
        "control": { "status": "current", "installed": "0.1.100", "offered": "0.1.100", "download_bytes": 64 },
        "app": { "status": "available", "offered": "0.2.48", "download_bytes": 87 }
    });
    let expected = json!([{ "component": "strata-q4-lite", "title": "Qwen4-35B-A3B", "installed": "0.1.99", "offered": "0.1.100", "download_bytes": 708 }]);
    assert_eq!(report(&raw)["items"], expected);
    assert_eq!(report(&json!({ "app": raw["app"], "engine": raw["engine"] })), json!({ "ok": true, "has_update": false, "items": [] }));
}

#[test]
fn progress_follows_the_strata_event_stream() {
    let mut p = Progress { active: true, ..Default::default() };
    let phase = |phase: &str, component: &str, message: &str| json!({ "event": "phase", "phase": phase, "component": component, "message": message });
    let bytes = |component: &str, done: u64, total: u64| {
        json!({ "event": "progress", "phase": "download", "component": component, "done": done, "total": total, "bytes_per_second": 10 })
    };
    p.apply(&phase("download", "control", "Downloading Control"));
    assert!(p.can_cancel);
    p.apply(&bytes("control", 40, 100));
    assert_eq!((p.done_bytes, p.eta_seconds), (40, Some(6)));
    p.apply(&bytes("control", 100, 100));
    p.apply(&phase("test", "control", "Test-starting Control 0.1.100"));
    assert!(!p.can_cancel && p.message == "Yeni sürüm deneniyor…" && p.detail == "Test-starting Control 0.1.100");
    assert!(p.completed_components.is_empty());

    p.apply(&bytes("strata-q4-lite", 50, 700));
    assert_eq!((p.completed_components.as_slice(), p.overall_done_bytes), (&["control".to_string()][..], 150));
    p.apply(&bytes("strata-q4-lite", 700, 700));
    p.apply(&phase("done", "strata-q4-lite", ""));
    assert_eq!((p.completed_components.len(), p.overall_done_bytes), (2, 800));
    let before = p.clone();
    p.apply(&json!({ "ok": true, "results": [] }));
    assert_eq!(p, before);
}

#[test]
fn a_failed_download_says_why() {
    for (detail, wanted) in [
        ("[WinError 112] Diskte yeterli yer yok: 'C:\\\\strata\\\\x.zip'", "yer kalmamış"),
        ("OSError: [Errno 28] No space left on device", "yer kalmamış"),
        ("[WinError 32] Dosya başka bir işlem tarafından kullanıldığından", "başka bir program"),
        ("[WinError 5] Erişim engellendi", "izin vermedi"),
        ("<urlopen error [Errno 11001] getaddrinfo failed>", "internete ulaşılamadı"),
        ("The read operation timed out", "internete ulaşılamadı"),
        ("HTTP Error 503: Service Unavailable", "sunucusu"),
        ("sha256 mismatch", "ya da diske"),
        ("", "ya da diske"),
    ] {
        assert!(download_problem(detail).contains(wanted), "{detail}");
    }
}

#[test]
fn a_failed_component_is_reported_even_without_a_top_level_error() {
    let partly = json!({ "ok": false, "results": [
        { "component": "control", "status": "updated" },
        { "component": "strata-q4-lite", "status": "failed", "exit_code": 6, "error": "no space" }
    ] });
    let Some(Failure::Error { message, detail }) = failure_of(&partly) else { panic!() };
    assert!(message.starts_with("İndirilemedi") && detail == "no space");
    assert!(matches!(failure_of(&json!({ "ok": false, "error": { "code": 130, "message": "stopped" } })), Some(Failure::Cancelled)));
    assert!(failure_of(&json!({ "ok": true, "results": [{ "status": "updated" }] })).is_none());
    assert!(failure_of(&json!({ "event": "progress" })).is_none());
}

#[test]
fn job_is_exclusive_and_always_ends() {
    begin().unwrap();
    assert!(begin().is_err() && holds_engine());
    assert!(!cancel(), "kurulum hazırlanırken durdurulacak indirme yok");
    drop(EndOnDrop);
    assert!(!holds_engine());
    assert_eq!(progress()["ok"], false);
    begin().unwrap();
    finish(Ok(()), Some(true));
    assert_eq!((&progress()["phase"], &progress()["model_restarted"]), (&json!("done"), &json!(true)));
}

#[test]
fn prunes_strata_versions_keeping_only_active_and_single_previous() {
    let root = std::env::temp_dir().join(format!("minus_strata_prune_{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join(".updates")).unwrap();
    fs::create_dir_all(root.join("control").join("0.1.96")).unwrap();
    fs::create_dir_all(root.join("control").join("0.1.98")).unwrap();
    fs::create_dir_all(root.join("control").join("0.1.99")).unwrap();
    fs::write(root.join("control").join("active.json"), r#"{"folder":"0.1.99"}"#).unwrap();

    for v in ["0.1.91-windows-x86_64-cuda-cuda13", "0.1.94-windows-x86_64-cuda-cuda13", "0.1.97-windows-x86_64-cuda-cuda13"] {
        fs::create_dir_all(root.join("engine").join(v)).unwrap();
    }
    fs::write(
        root.join(".updates").join("state.json"),
        r#"{"control":{"previous":{"folder":"0.1.98"}},"engine":{"active":"0.1.97-windows-x86_64-cuda-cuda13","previous":"0.1.94-windows-x86_64-cuda-cuda13"}}"#,
    ).unwrap();

    for v in ["0.1.94-windows-x86_64-cuda-cuda13", "0.1.97-windows-x86_64-cuda-cuda13", "0.1.99-windows-x86_64-cuda-cuda13"] {
        fs::create_dir_all(root.join("shapes").join("dsv41").join("engine").join(v)).unwrap();
    }

    let removed = prune_old_strata_components(&root);
    assert_eq!(removed.len(), 3, "removed: {removed:?}");
    assert!(!root.join("control").join("0.1.96").exists());
    assert!(root.join("control").join("0.1.98").exists());
    assert!(root.join("control").join("0.1.99").exists());
    assert!(root.join("control").join("active.json").is_file());
    assert!(!root.join("engine").join("0.1.91-windows-x86_64-cuda-cuda13").exists());
    assert!(root.join("engine").join("0.1.94-windows-x86_64-cuda-cuda13").exists());
    assert!(root.join("engine").join("0.1.97-windows-x86_64-cuda-cuda13").exists());
    assert!(!root.join("shapes").join("dsv41").join("engine").join("0.1.94-windows-x86_64-cuda-cuda13").exists());
    assert!(root.join("shapes").join("dsv41").join("engine").join("0.1.97-windows-x86_64-cuda-cuda13").exists());
    assert!(root.join("shapes").join("dsv41").join("engine").join("0.1.99-windows-x86_64-cuda-cuda13").exists());

    // İkinci çağrıda hiçbir şey silinmemeli (yalnızca 2 sürüm kaldı)
    assert!(prune_old_strata_components(&root).is_empty());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn sync_strata_profile_vision_exe_rewrites_stale_and_missing_versions() {
    let root = std::env::temp_dir().join(format!("minus_sync_vis_{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let comp = root.join("components");
    let q4_eng = comp.join("shapes").join("q4_lite").join("engine");
    let new_ver = q4_eng.join("0.1.99-windows-x86_64-cuda-cuda13");
    let old_ver = q4_eng.join("0.1.97-windows-x86_64-cuda-cuda13");
    fs::create_dir_all(&new_ver).unwrap();
    fs::create_dir_all(&old_ver).unwrap();
    fs::create_dir_all(comp.join("shapes").join("q4_lite").join(".updates")).unwrap();
    let new_vis = new_ver.join("strata-vision.exe");
    fs::write(&new_vis, b"exe").unwrap();
    fs::write(old_ver.join("strata-vision.exe"), b"old").unwrap();
    let state_txt = json!({"engine":{"unproven":{"folder":"0.1.99-windows-x86_64-cuda-cuda13","version":"0.1.99"},"proven_folder":"0.1.97-windows-x86_64-cuda-cuda13","previous":"0.1.97-windows-x86_64-cuda-cuda13"}}).to_string();
    fs::write(comp.join("shapes").join("q4_lite").join(".updates").join("state.json"), state_txt).unwrap();

    let prof_dir = root.join("profiles");
    fs::create_dir_all(&prof_dir).unwrap();
    let p1 = prof_dir.join("strata-test.json");
    let dead_exe = q4_eng.join("0.1.93-windows-x86_64-cuda-cuda13").join("strata-vision.exe");
    let with_bom = format!("\u{FEFF}{}", json!({ "model_name": "qwen4", "vision": { "exe": dead_exe.to_string_lossy() } }));
    fs::write(&p1, with_bom).unwrap();

    let synced = sync_strata_profile_vision_exe_in_dirs(&comp, &[(prof_dir.clone(), Some("strata-"))]);
    assert_eq!(synced.len(), 1);
    let after: Value = serde_json::from_str(&fs::read_to_string(&p1).unwrap()).unwrap();
    assert_eq!(after["vision"]["exe"].as_str(), Some(new_vis.to_string_lossy().as_ref()));
    assert!(sync_strata_profile_vision_exe_in_dirs(&comp, &[(prof_dir.clone(), Some("strata-"))]).is_empty());
    let _ = fs::remove_dir_all(&root);
}

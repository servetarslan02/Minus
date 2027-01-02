use super::*;

#[test]
fn io_guard_config_clamp_and_persistence() {
    let low = IoGuardConfig {
        enabled: true,
        max_mb_s: 5,
    }
    .normalized();
    assert_eq!(low.max_mb_s, IO_GUARD_MIN_MB_S);

    let high = IoGuardConfig {
        enabled: true,
        max_mb_s: 99999,
    }
    .normalized();
    assert_eq!(high.max_mb_s, IO_GUARD_MAX_MB_S);

    let tmp = std::env::temp_dir().join(format!(
        "minus_io_guard_test_{}.json",
        std::process::id()
    ));
    save_io_guard_config(&tmp, &low).expect("save should succeed");
    let loaded = load_io_guard_config(&tmp);
    assert_eq!(loaded, low);
    let _ = fs::remove_file(&tmp);
}

/// Eski dosyadaki düşük öncelik alanı motoru sürekli yavaşlatıyordu; artık okunmaz ve dosya yine açılır.
#[test]
fn old_low_priority_setting_is_ignored() {
    let cfg: IoGuardConfig = serde_json::from_str(r#"{"enabled":true,"max_mb_s":800,"low_priority":true}"#).unwrap();
    assert_eq!(cfg, IoGuardConfig { enabled: true, max_mb_s: 800 });
}

#[test]
fn a_cool_disk_is_never_slowed() {
    assert!(!disk_needs_rest(false, Some((71, 84))), "8 saniye tam hız okumadan sonraki gerçek değer");
    assert!(disk_needs_rest(false, Some((76, 84))));
    assert!(disk_needs_rest(true, Some((73, 84))), "biraz soğuyunca hemen bırakıp yeniden ısıtmaz");
    assert!(!disk_needs_rest(true, Some((71, 84))));
    assert!(disk_needs_rest(false, None), "sıcaklık okunamıyorsa yalnızca süreye bakılır");
}

#[test]
fn engine_load_is_what_the_disk_really_did() {
    const MB: u64 = 1024 * 1024;
    assert_eq!(engine_disk_bytes(5 * MB, 900 * MB, Some(730 * MB)), 730 * MB, "bellek eşlemeyle okunan model sayılır");
    assert_eq!(engine_disk_bytes(3000 * MB, 0, Some(2 * MB)), 2 * MB, "önbellekten gelen okuma SSD yükü değildir");
    assert_eq!(engine_disk_bytes(0, 0, Some(900 * MB)), 0, "başka programın okuması motoru frenletmez");
    assert_eq!(engine_disk_bytes(40 * MB, 900 * MB, None), 40 * MB, "disk sayacı yoksa süreç sayacı kullanılır");
}

#[test]
fn io_guard_token_bucket_throttles_excess_and_caps_pause() {
    // Limit 100 MB/s, 0.15s penceresinde 15 MB izinli; 150 MB okunursa frenleme tetiklenmeli ama <= 350ms kalmalı
    let (debt, pause_ms) = compute_throttle_step(0.0, 150 * 1024 * 1024, 0.15, 100);
    assert!((MIN_SINGLE_PAUSE_MS..=MAX_SINGLE_PAUSE_MS).contains(&pause_ms));
    assert!(debt >= 0.0);

    // Limit altındaki okuma (5 MB / 0.15s < 15 MB) frenleme yapmamalı
    let (debt2, pause2) = compute_throttle_step(0.0, 5 * 1024 * 1024, 0.15, 100);
    assert_eq!(pause2, 0);
    assert_eq!(debt2, 0.0);
}

#[cfg(windows)]
#[test]
fn io_guard_windows_self_io_and_tree() {
    let my_pid = std::process::id();
    let (all, _kids) = win_io::collect_process_tree(&[my_pid]);
    assert!(all.contains(&my_pid));
    let counters = win_io::get_process_io_counters(my_pid);
    assert!(counters.is_some(), "GetProcessIoCounters mevcut süreç için dönmeli");
}

#[cfg(windows)]
#[test]
fn io_guard_suspend_guard_resumes_child_cleanly() {
    use std::process::{Command, Stdio};
    let mut child = Command::new("cmd")
        .args(["/C", "ping -n 4 127.0.0.1 >NUL"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("test child spawn");
    let pid = child.id();
    {
        let _guard = win_io::SuspendGuard::suspend_pids(&[pid]);
        std::thread::sleep(Duration::from_millis(40));
    }
    // Drop sonrası süreç hâlâ canlı olmalı ve temizce sonlandırılabilmeli
    assert!(matches!(child.try_wait(), Ok(None)));
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(windows)]
#[test]
fn io_guard_live_disk_io_throttles_real_process() {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let tmp_bin = std::env::temp_dir().join(format!(
        "minus_io_guard_live_{}.bin",
        std::process::id()
    ));
    {
        let mut f = fs::File::create(&tmp_bin).expect("temp test bin create");
        let chunk = vec![0x5Au8; 1024 * 1024]; // 1 MB
        for _ in 0..64 {
            f.write_all(&chunk).expect("write 64 MB");
        }
        let _ = f.flush();
    }

    let total_mb: f64 = 1280.0; // 20 x 64 MB = 1.28 GB gerçek okuma
    let ps_reader = format!(
        "$p='{}'; $buf=New-Object byte[] (1024*1024); for($i=0;$i -lt 20;$i++){{ $fs=[System.IO.File]::OpenRead($p); while($fs.Read($buf,0,$buf.Length) -gt 0){{}}; $fs.Close() }}",
        tmp_bin.display()
    );

    // 1) Koruma KAPALI: 1.28 GB sınırsız okuma ölçümü
    let t_free = Instant::now();
    let status_free = Command::new("powershell")
        .args(["-NoProfile", "-Command", &ps_reader])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .expect("unthrottled reader");
    assert!(status_free.success(), "sınırsız okuyucu hata verdi");
    let free_ms = t_free.elapsed().as_millis() as u64;
    let free_mb_s = total_mb / (free_ms.max(1) as f64 / 1000.0);

    // 2) Koruma AÇIK (Limit = 200 MB/s): aynı 1.28 GB okumayı 40ms hassasiyetli watchdog ile frenle
    let t_lim = Instant::now();
    let mut child = Command::new("powershell")
        .args(["-NoProfile", "-Command", &ps_reader])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("throttled reader spawn");
    let root_pid = child.id();

    let mut prev_counters: HashMap<u32, (u64, u64)> = HashMap::new();
    let mut debt_bytes: f64 = 0.0;
    let mut last_tick = Instant::now();
    let mut pause_count: u64 = 0;
    let mut pause_ms_total: u64 = 0;
    let mut total_measured_bytes: u64 = 0;

    loop {
        if let Ok(Some(exit_status)) = child.try_wait() {
            assert!(exit_status.success(), "frenlenen okuyucu temiz bitmeli");
            break;
        }
        let (all_pids, child_pids) = win_io::collect_process_tree(&[root_pid]);
        let now = Instant::now();
        let dt_sec = now.duration_since(last_tick).as_secs_f64().max(0.02);
        last_tick = now;

        let mut delta_total: u64 = 0;
        for &pid in &all_pids {
            if let Some((r, w)) = win_io::get_process_io_counters(pid) {
                if let Some(&(pr, pw)) = prev_counters.get(&pid) {
                    delta_total = delta_total
                        .saturating_add(r.saturating_sub(pr))
                        .saturating_add(w.saturating_sub(pw));
                }
                prev_counters.insert(pid, (r, w));
            }
        }
        total_measured_bytes = total_measured_bytes.saturating_add(delta_total);

        let (next_debt, pause_ms) = compute_throttle_step(debt_bytes, delta_total, dt_sec, 200);
        debt_bytes = next_debt;
        if pause_ms > 0 {
            let targets = if !child_pids.is_empty() {
                &child_pids
            } else {
                &all_pids
            };
            {
                let _guard = win_io::SuspendGuard::suspend_pids(targets);
                std::thread::sleep(Duration::from_millis(pause_ms));
            }
            last_tick = Instant::now();
            pause_count += 1;
            pause_ms_total += pause_ms;
        }
        std::thread::sleep(Duration::from_millis(SAMPLE_INTERVAL_ACTIVE_MS));
    }

    let lim_ms = t_lim.elapsed().as_millis() as u64;
    let lim_mb_s = total_mb / (lim_ms.max(1) as f64 / 1000.0);
    let _ = fs::remove_file(&tmp_bin);

    println!(
        "LIVE_IO_GUARD_BENCH: 1280MB | unthrottled={}ms ({:.1} MB/s) | throttled_200mbs={}ms ({:.1} MB/s) | measured={:.1} MB | pauses={} ({}ms)",
        free_ms,
        free_mb_s,
        lim_ms,
        lim_mb_s,
        total_measured_bytes as f64 / (1024.0 * 1024.0),
        pause_count,
        pause_ms_total
    );

    assert!(
        total_measured_bytes >= 800 * 1024 * 1024,
        "GetProcessIoCounters gerçek okumayı ölçmeli (ölçülen={} MB)",
        total_measured_bytes / (1024 * 1024)
    );
    assert!(pause_count >= 3, "Frenleme en az 3 kez tetiklenmeli (gerçek={pause_count})");
    assert!(
        pause_ms_total * 4 >= lim_ms,
        "Sınırın katlarca üstündeki okuyucu sürenin en az dörtte birinde duraklatılmalı (duraklama={pause_ms_total}ms, toplam={lim_ms}ms)"
    );
}

#[test]
fn io_guard_first_six_seconds_are_unlimited() {
    let mut s = 0u64;
    // 5,9 saniye boyunca sınırın üstünde: henüz fren yok
    for _ in 0..59 {
        s = update_sustained_over_ms(s, 1200.0, 800, 100);
    }
    assert!(s < IO_GUARD_BURST_GRACE_MS);

    // 6. saniyede koruma devreye girer
    s = update_sustained_over_ms(s, 1200.0, 800, 100);
    assert!(s >= IO_GUARD_BURST_GRACE_MS);

    // Yük sınırın altına (<= %85) inince sayaç 2 kat hızla geri sayar
    s = update_sustained_over_ms(s, 400.0, 800, 1500);
    assert_eq!(s, 3000);
}

#[cfg(windows)]
#[test]
fn io_guard_system_disk_monitor_reads_live_io() {
    use std::io::Write;
    let mut mon = win_io::SystemDiskMonitor::new();
    std::thread::sleep(Duration::from_millis(350));
    let (r0, w0) = mon.sample();
    println!("BEFORE: read={r0:.2} MB/s write={w0:.2} MB/s");

    let tmp = std::env::temp_dir().join(format!("minus_pdh_proof_{}.bin", std::process::id()));
    {
        let mut f = fs::File::create(&tmp).expect("create temp proof file");
        let buf = vec![0xA5u8; 4 * 1024 * 1024]; // 4 MB
        for _ in 0..24 {
            f.write_all(&buf).expect("write 96 MB");
        }
        f.sync_all().expect("sync_all to physical SSD");
    }
    std::thread::sleep(Duration::from_millis(350));
    let (r1, w1) = mon.sample();
    println!("AFTER 96MB sync_all: read={r1:.2} MB/s write={w1:.2} MB/s");
    let _ = fs::remove_file(&tmp);
    assert!(
        w1 > 5.0 || r1 > 5.0,
        "PDH SystemDiskMonitor 96 MB gerçek disk yazmasını yakalamalıydı (read={r1:.2}, write={w1:.2})"
    );
}

#[cfg(windows)]
#[test]
fn io_guard_recovers_and_cleans_orphaned_suspended_pid_marker() {
    let marker = std::env::temp_dir().join(format!(
        "minus_io_guard_orphan_test_{}.pids",
        std::process::id()
    ));
    // Geçersiz/kapanmış PID ve kendi PID'imiz ile çökme sonrası kurtarma dosyasını simüle et
    let content = format!("0\n{}\n9999999\ninvalid\n", std::process::id());
    fs::write(&marker, content).unwrap();
    assert!(marker.exists());
    let resumed = win_io::recover_orphaned_suspended_pids_from(&marker);
    assert_eq!(resumed, 0);
    assert!(!marker.exists(), "Kurtarma dosyası recovery sonrası temizlenmeli");

    // Marker yazma ve boş liste ile temizleme
    win_io::write_suspended_pids_marker(&marker, &[12345, 67890]);
    assert!(marker.exists());
    assert_eq!(fs::read_to_string(&marker).unwrap(), "12345\n67890");
    win_io::write_suspended_pids_marker(&marker, &[]);
    assert!(!marker.exists());
}

#[cfg(windows)]
#[test]
fn io_guard_live_suspend_crash_simulation_recovers_real_child_process() {
    let mut child = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-Command", "Start-Sleep -Seconds 30"])
        .spawn()
        .expect("test çocuk süreci başlatılabilmeli");
    let pid = child.id();

    let marker = win_io::suspended_pids_marker_path();
    let guard = win_io::SuspendGuard::suspend_pids(&[pid]);
    // Ani çökme (TerminateProcess / panic=abort) simülasyonu: Drop çalışmasın!
    std::mem::forget(guard);

    let recorded = fs::read_to_string(&marker).unwrap_or_default();
    assert!(
        recorded.lines().any(|l| l.trim() == pid.to_string()),
        "Kurtarma dosyası askıya alınan gerçek PID'i ({pid}) içermeli, bulunan: {recorded:?}"
    );

    let resumed = win_io::recover_orphaned_suspended_pids_from(&marker);
    assert!(resumed >= 1, "Gerçek askıya alınmış süreç en az 1 kez devam ettirilmeli, resumed={resumed}");
    assert!(!marker.exists(), "Kurtarma sonrası marker dosyası silinmeli");

    // Temizlik
    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn io_guard_max_mb_s_clamps_in_u64_before_u32_cast() {
    // 2^32 + 1 = 4294967297 -> u32 cast önce yapılsaydı 1 -> 30'a düşerdi;
    // u64'te clamp edilince IO_GUARD_MAX_MB_S (1200) olmalı.
    let huge_u64: u64 = (u32::MAX as u64) + 2;
    assert_eq!(clamp_io_guard_max_mb_s(&json!(huge_u64)), Some(IO_GUARD_MAX_MB_S));
    assert_eq!(clamp_io_guard_max_mb_s(&json!(0)), Some(IO_GUARD_MIN_MB_S));
}

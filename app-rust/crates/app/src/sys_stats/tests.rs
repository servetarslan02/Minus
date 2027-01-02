use super::*;

#[test]
fn sys_stats_live_telemetry_check() {
    let gpu = query_gpu_stats_live();
    let cpu = query_cpu_stats_live_once();
    let ram = query_system_ram_live();
    let disk = query_disk_stats_live();
    #[cfg(windows)]
    {
        if let Some(mut emi) = EmiCpuPowerMeter::open() {
            println!(
                "EMI opened: channel='{}' ({}/{})",
                emi.channel_name, emi.target_channel, emi.channel_count
            );
            std::thread::sleep(Duration::from_millis(500));
            let w1 = emi.sample_watts();
            std::thread::sleep(Duration::from_millis(500));
            let w2 = emi.sample_watts();
            println!("EMI watts: sample1={:?}, sample2={:?}", w1, w2);
        } else {
            println!("EMI open() returned None");
        }
    }
    println!("GPU: {:?}", gpu);
    println!("CPU: {:?}", cpu);
    println!("RAM: {:?}", ram);
    println!("DISK: {:?}", disk);
    assert!(cpu.is_some());
    assert!(ram.is_some());
    assert!(disk.is_some());
}

#[test]
fn emi_channel_count_and_expected_bytes_reject_overflow_and_bounds() {
    assert_eq!(validate_emi_channel_count(0), None);
    assert_eq!(validate_emi_channel_count(1), Some(1));
    assert_eq!(validate_emi_channel_count(128), Some(128));
    assert_eq!(validate_emi_channel_count(129), None);
    assert_eq!(validate_emi_channel_count(usize::MAX), None);

    assert_eq!(emi_expected_bytes(0, 16), None);
    assert_eq!(emi_expected_bytes(129, 16), None);
    assert_eq!(emi_expected_bytes(4, 16), Some(64));
    assert_eq!(emi_expected_bytes(16, usize::MAX), None);
}

#[cfg(windows)]
#[test]
fn extract_windows_drive_letter_handles_relative_verbatim_and_unc() {
    assert_eq!(extract_windows_drive_letter(r"C:\Users\serve\Minus"), Some('C'));
    assert_eq!(extract_windows_drive_letter(r"\\?\d:\Projects"), Some('D'));
    assert_eq!(extract_windows_drive_letter(r"Minus\data"), None);
    assert_eq!(extract_windows_drive_letter(r"\\server\share\path"), None);
    assert_eq!(extract_windows_drive_letter(""), None);
}

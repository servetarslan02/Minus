use super::*;

#[test]
fn a_stopped_command_is_killed_and_others_report_their_code() {
    let spawn = |script: &str| Command::new("cmd.exe").args(["/d", "/c", script]).stdout(std::process::Stdio::null()).spawn().unwrap();
    let soon = |ms| std::time::Instant::now() + Duration::from_millis(ms);
    assert!(matches!(wait_for_command(&mut spawn("exit 7"), soon(5000), ""), Ok(Some(Some(7)))));
    let mut long = spawn("ping -n 60 127.0.0.1");
    assert!(matches!(wait_for_command(&mut long, soon(150), ""), Ok(None)), "süre dolunca süreç yaşar");
    let tasks = crate::v4::system::global_tool_tasks();
    tasks.start_task("s:durdur", "powershell").unwrap();
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_millis(200));
        crate::v4::system::global_tool_tasks().cancel("s:durdur");
    });
    let started = std::time::Instant::now();
    assert!(wait_for_command(&mut long, soon(20_000), "s:durdur").is_err());
    assert!(started.elapsed() < Duration::from_secs(5) && long.try_wait().unwrap().is_some(), "süreç hâlâ çalışıyor");
}

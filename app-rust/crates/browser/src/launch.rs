//! Chromium tabanlı tarayıcıyı bulur ve açar.

use minus_core::Locked as _;
use super::*;

/// Sistemdeki Chrome, Chromium ve Edge adaylarını platforma göre döndürür.
pub fn find_system_chromium_candidates() -> Vec<PathBuf> {
    #[cfg(target_os = "windows")]
    let candidates: &[&str] = &[
        r"C:\Program Files\Google\Chrome\Application\chrome.exe",
        r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
        r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
        r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
    ];
    #[cfg(target_os = "macos")]
    let candidates: &[&str] = &[
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
        "/Applications/Chromium.app/Contents/MacOS/Chromium",
    ];
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    let candidates: &[&str] = &[
        "/usr/bin/google-chrome",
        "/usr/bin/google-chrome-stable",
        "/usr/bin/chromium",
        "/usr/bin/chromium-browser",
        "/usr/bin/microsoft-edge",
    ];
    candidates
        .iter()
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .collect()
}

/// Yalnızca TCP portunun açık olması yetmez; `/json/version` CDP yanıtını doğrulayarak
/// başka bir servisin CDP portu sanılmasını önler.
pub(crate) fn cdp_port_ready(port: u16) -> bool {
    use std::io::{Read, Write};
    let sa = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let Ok(mut stream) = std::net::TcpStream::connect_timeout(&sa, std::time::Duration::from_millis(200)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_millis(250)));
    let _ = stream.set_write_timeout(Some(std::time::Duration::from_millis(250)));
    let req = format!("GET /json/version HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    if stream.write_all(req.as_bytes()).is_err() {
        return false;
    }
    let mut buf = [0u8; 2048];
    let Ok(n) = stream.read(&mut buf) else {
        return false;
    };
    let text = String::from_utf8_lossy(&buf[..n]);
    let first_line = text.lines().next().unwrap_or("");
    first_line.starts_with("HTTP/1.") && first_line.contains(" 200")
        && (text.contains("webSocketDebuggerUrl") || text.contains("\"Browser\""))
}

static CDP_PORT: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(9222);

/// Modelin sürdüğü tarayıcının dinlediği port.
pub fn cdp_port() -> u16 {
    CDP_PORT.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn set_cdp_port(port: u16) {
    CDP_PORT.store(port, std::sync::atomic::Ordering::Relaxed);
}

pub(super) static CDP_LAUNCH_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub fn launch_cdp_browser(
    supervisor: &Arc<ProcessSupervisor>,
    profile_dir: &Path,
    cdp_port: u16,
) -> Value {
    let _launch_guard = CDP_LAUNCH_LOCK.locked();
    if cdp_port_ready(cdp_port) {
        return json!({
            "ok": true,
            "ready": true,
            "already_running": true,
            "cdp_port": cdp_port
        });
    }
    let candidates = find_system_chromium_candidates();
    if candidates.is_empty() {
        return minus_core::fail("Sistemde Chrome veya Edge bulunamadı.");
    }
    let _ = std::fs::create_dir_all(profile_dir);
    let mut errors: Vec<String> = Vec::new();

    for (idx, exe) in candidates.iter().enumerate() {
        let mut cmd = Command::new(exe);
        cmd.args([
            &format!("--remote-debugging-port={cdp_port}"),
            &format!("--user-data-dir={}", profile_dir.display()),
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-extensions",
            "--disable-sync",
            "--disable-background-networking",
            "--disable-component-update",
            "--disable-default-apps",
            "--disable-renderer-backgrounding",
            "--disable-background-timer-throttling",
            "--disable-features=TranslateUI,OptimizationHints,MediaRouter",
            "--metrics-recording-only",
            "--no-pings",
            "--window-size=1280,800",
            "--headless=new",
            "about:blank",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null());
        #[cfg(windows)]
        cmd.creation_flags(minus_core::CREATE_NO_WINDOW);

        match cmd.spawn() {
            Ok(child) => {
                let pid = supervisor.register_child("cdp-browser", child, true);
                let mut ready = false;
                let mut exited_early: Option<String> = None;
                for _ in 0..100 {
                    if cdp_port_ready(cdp_port) {
                        ready = true;
                        break;
                    }
                    if let Some(status) = supervisor.exit_status("cdp-browser") {
                        exited_early = Some(format!("exit {status}"));
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                if ready {
                    return json!({
                        "ok": true,
                        "ready": true,
                        "pid": pid,
                        "cdp_port": cdp_port,
                        "browser": exe.to_string_lossy(),
                        "fallback_used": idx > 0
                    });
                }
                supervisor.stop_child("cdp-browser");
                errors.push(format!(
                    "{}: {}",
                    exe.file_name().and_then(|n| n.to_str()).unwrap_or("browser"),
                    exited_early.unwrap_or_else(|| format!("port {cdp_port} 10s içinde açılmadı"))
                ));
            }
            Err(e) => {
                errors.push(format!(
                    "{}: {}",
                    exe.file_name().and_then(|n| n.to_str()).unwrap_or("browser"),
                    e
                ));
            }
        }
    }

    json!({
        "ok": false,
        "ready": false,
        "cdp_port": cdp_port,
        "error": format!("CDP tarayıcı başlatılamadı ({})", errors.join(" | "))
    })
}

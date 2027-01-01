//! `cloudflared` ile geçici dış adres. Süreci `ProcessSupervisor` yönetir; Minus kapanınca o da kapanır.

use minus_core::ProcessSupervisor;
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    io::{BufRead, BufReader, Read},
    path::Path,
    process::{Command, Stdio},
    sync::{Arc, Condvar, Mutex, MutexGuard},
    time::Duration,
};

const NAME: &str = "cloudflared";
/// Arayüz isteği otuz saniyede bırakır.
const URL_WAIT: Duration = Duration::from_secs(25);
const LINES_KEPT: usize = 4;
const MAX_LINE: u64 = 16 * 1024;
/// Cloudflare'in kendi sınırı: hızlı tünel, yanıtı parça parça iletmeyi desteklemiyor.
const LIMIT: &str = "Cloudflare hızlı tüneli canlı yanıt akışını (SSE) desteklemiyor; sohbet yanıtı gecikebilir ya da yarım kalabilir.";

#[derive(Default)]
struct Progress {
    url: Option<String>,
    last_lines: VecDeque<String>,
    ended: bool,
}

/// Çalışan tünelin çıktısından öğrenilenler.
#[derive(Default)]
struct Watch {
    progress: Mutex<Progress>,
    changed: Condvar,
}

impl Watch {
    fn progress(&self) -> MutexGuard<'_, Progress> {
        self.progress.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn follow(&self, output: impl Read) {
        let mut output = BufReader::new(output);
        let mut line = Vec::new();
        loop {
            line.clear();
            if !matches!((&mut output).take(MAX_LINE).read_until(b'\n', &mut line), Ok(1..)) {
                break;
            }
            let text = String::from_utf8_lossy(&line).trim().to_string();
            let mut progress = self.progress();
            if let Some(url) = extract_trycloudflare_url(&text) {
                progress.url = Some(url);
                self.changed.notify_all();
            }
            if !text.is_empty() {
                progress.last_lines.push_back(text.chars().take(300).collect());
                if progress.last_lines.len() > LINES_KEPT {
                    progress.last_lines.pop_front();
                }
            }
        }
        self.progress().ended = true;
        self.changed.notify_all();
    }
}

static RUNNING: Mutex<Option<(u16, Arc<Watch>)>> = Mutex::new(None);

fn running() -> MutexGuard<'static, Option<(u16, Arc<Watch>)>> {
    RUNNING.lock().unwrap_or_else(|e| e.into_inner())
}

/// Tüneli açar ve adresini bekler. Zaten açıksa aynı adresi verir; yeniden başlatmak adresi değiştirirdi.
pub fn start_cloudflare_tunnel(cloudflared_exe: &Path, supervisor: &Arc<ProcessSupervisor>, local_port: u16) -> Value {
    if !cloudflared_exe.is_file() {
        return json!({ "ok": false, "error": format!("cloudflared.exe bulunamadı: {}", cloudflared_exe.display()) });
    }
    let mut command = Command::new(cloudflared_exe);
    command.args(["tunnel", "--no-autoupdate", "--url", &format!("http://127.0.0.1:{local_port}")]);
    start(command, supervisor, local_port, URL_WAIT)
}

fn start(mut command: Command, supervisor: &Arc<ProcessSupervisor>, port: u16, wait: Duration) -> Value {
    let watch = {
        let mut slot = running();
        match slot.as_ref().filter(|(open, watch)| *open == port && !watch.progress().ended) {
            Some((_, watch)) => watch.clone(),
            None => {
                command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
                #[cfg(windows)]
                std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
                let mut child = match command.spawn() {
                    Ok(child) => child,
                    Err(e) => return json!({ "ok": false, "error": format!("cloudflared başlatılamadı: {e}") }),
                };
                let watch = Arc::new(Watch::default());
                if let Some(output) = child.stderr.take() {
                    let watch = watch.clone();
                    std::thread::spawn(move || watch.follow(output));
                }
                supervisor.register_child(NAME, child, true);
                *slot = Some((port, watch.clone()));
                watch
            }
        }
    };
    let waited = watch.changed.wait_timeout_while(watch.progress(), wait, |p| p.url.is_none() && !p.ended);
    let (progress, _) = waited.unwrap_or_else(|e| e.into_inner());
    if progress.ended {
        let why = progress.last_lines.iter().cloned().collect::<Vec<_>>().join(" | ");
        let error = if why.is_empty() { "cloudflared adres vermeden kapandı.".to_string() } else { format!("cloudflared adres vermeden kapandı: {why}") };
        return json!({ "ok": false, "error": error });
    }
    let message = match &progress.url {
        Some(url) => format!("Cloudflare tüneli hazır: {url}"),
        None => "cloudflared çalışıyor ama adresi henüz gelmedi. Birkaç saniye sonra yeniden basın.".to_string(),
    };
    json!({ "ok": true, "started": true, "url": progress.url, "target_port": port, "message": message, "warning": LIMIT })
}

pub fn stop_cloudflare_tunnel(supervisor: &ProcessSupervisor) -> Value {
    running().take();
    json!({ "ok": true, "stopped": supervisor.stop_child(NAME) })
}

pub fn tunnel_status() -> Value {
    let open = running().as_ref().map(|(_, watch)| watch.clone()).filter(|watch| !watch.progress().ended);
    json!({ "ok": true, "running": open.is_some(), "url": open.and_then(|watch| watch.progress().url.clone()) })
}

/// Satırdaki `https://….trycloudflare.com` adresi; yolunda ya da kullanıcı bölümünde bu adı taşıyan başka site sayılmaz.
fn extract_trycloudflare_url(line: &str) -> Option<String> {
    line.split("https://").skip(1).find_map(|rest| {
        let host = rest.split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_' | '@'))).next()?.trim_end_matches('.');
        let name = host.strip_suffix(".trycloudflare.com")?;
        let label = |l: &str| (1..=63).contains(&l.len()) && !l.starts_with('-') && !l.ends_with('-') && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
        name.split('.').all(label).then(|| format!("https://{}", host.to_ascii_lowercase()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_real_tunnel_address_is_taken() {
        for (line, url) in [
            ("2026-12-29 INF |  https://bright-river-42.trycloudflare.com  |", Some("https://bright-river-42.trycloudflare.com")),
            ("INF Docs: https://developers.cloudflare.com/docs | https://cool-sky-99.trycloudflare.com.", Some("https://cool-sky-99.trycloudflare.com")),
            ("adres yok", None),
            ("https://invalid.local", None),
            ("https://attacker.example/fake.trycloudflare.com", None),
            ("https://evil@good.trycloudflare.com", None),
            ("https://.trycloudflare.com", None),
            ("https://bad_host.trycloudflare.com", None),
            ("https://-bad-host.trycloudflare.com", None),
        ] {
            assert_eq!(extract_trycloudflare_url(line).as_deref(), url, "{line}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_late_address_is_found_kept_and_dropped_on_stop() {
        let supervisor = ProcessSupervisor::new();
        let script = |text: &str| {
            let mut command = Command::new("cmd");
            command.args(["/c", text]);
            command
        };
        let died = start(script("echo ERR failed to request quick Tunnel 1>&2"), &supervisor, 1, Duration::from_secs(10));
        assert_eq!(died["ok"], false);
        assert!(died["error"].as_str().unwrap().contains("failed to request"), "{died}");

        let slow = "ping -n 3 127.0.0.1 >nul & echo INF https://late-one.trycloudflare.com 1>&2 & ping -n 30 127.0.0.1 >nul";
        let early = start(script(slow), &supervisor, 2, Duration::from_millis(50));
        assert!(early["ok"] == true && early["url"].is_null(), "{early}");
        // İkinci basış süreci yeniden başlatmaz, aynı tünelin adresini bekler.
        let late = start(script("exit 1"), &supervisor, 2, Duration::from_secs(20));
        assert_eq!(late["url"], "https://late-one.trycloudflare.com", "{late}");
        assert_eq!(tunnel_status()["url"], "https://late-one.trycloudflare.com");
        assert_eq!(stop_cloudflare_tunnel(&supervisor)["stopped"], true);
        assert_eq!(tunnel_status()["running"], false);
    }
}

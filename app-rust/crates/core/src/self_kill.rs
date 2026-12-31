//! Ajanın kabuk komutuyla Minus'u veya üzerinde çalıştığı model motorunu kapatmasını önler:
//! ikisinden biri kapanırsa sohbet kopar.

use std::{
    collections::BTreeSet,
    sync::{LazyLock, Mutex, PoisonError},
};

const PROTECTED_IMAGES: &[&str] = &[
    "minus",
    "llama-server",
    "whisper-server",
    "audiocpp_server",
    "audiocpp-server",
    "strata",
    "strata-server",
    "cloudflared",
    "embed-server",
];

/// Tırnak içinde bile kapatma sayılan sözcükler.
const KILL_TOKENS: &[&str] = &[
    "stop-process",
    "spps",
    "taskkill",
    "tskill",
    "pskill",
    "pkill",
    "killall",
    "kill-process",
    "remove-ciminstance",
];

/// Uygulamanın tek öz-koruma kaydı.
pub fn self_kill_guard() -> &'static SelfKillGuard {
    static GUARD: LazyLock<SelfKillGuard> = LazyLock::new(|| {
        let guard = SelfKillGuard::default();
        guard.protect_ports([crate::web_port(), crate::llama_port(), crate::strata_port()]);
        guard
    });
    &GUARD
}

#[derive(Default)]
pub struct SelfKillGuard {
    pids: Mutex<BTreeSet<u32>>,
    ports: Mutex<BTreeSet<u16>>,
}

impl SelfKillGuard {
    pub fn protect_pid(&self, pid: u32) {
        self.pids.lock().unwrap_or_else(PoisonError::into_inner).insert(pid);
    }

    pub fn unprotect_pid(&self, pid: u32) {
        self.pids.lock().unwrap_or_else(PoisonError::into_inner).remove(&pid);
    }

    /// Portun kendisini ve denetim anında onu dinleyen süreci korur; motor sonradan başlasa da geçerlidir.
    pub fn protect_ports(&self, ports: impl IntoIterator<Item = u16>) {
        self.ports.lock().unwrap_or_else(PoisonError::into_inner).extend(ports);
    }

    pub fn check_shell_command(&self, command: &str) -> Result<(), String> {
        let targets = normalize_shell(&without_directory_changes(command));
        if !is_kill_command(command, &targets) {
            return Ok(());
        }
        if let Some(image) = PROTECTED_IMAGES.iter().find(|image| names_image(&targets, image)) {
            return Err(refusal(&format!("'{image}' süreci")));
        }
        let numbers: BTreeSet<u32> = numbers(&targets).collect();
        if numbers.is_empty() {
            return Ok(());
        }
        let own = std::process::id();
        if numbers.contains(&own) {
            return Err(refusal(&format!("PID {own}")));
        }
        if let Some(pid) = self.pids.lock().unwrap_or_else(PoisonError::into_inner).intersection(&numbers).next() {
            return Err(refusal(&format!("PID {pid}")));
        }
        let ports = self.ports.lock().unwrap_or_else(PoisonError::into_inner).clone();
        for port in ports {
            if numbers.contains(&u32::from(port))
                || crate::pid_listening_on(port).is_some_and(|pid| numbers.contains(&pid))
            {
                return Err(refusal(&format!("{port} portunu dinleyen süreç")));
            }
        }
        Ok(())
    }
}

fn refusal(what: &str) -> String {
    format!("ENGELLENDI (self_kill_guard): {what} Minus'un kendisine veya model motoruna ait; kapatılırsa sohbet kopar.")
}

/// Kabuk gizlemelerini çözer: küçük harf, kaçış karakterleri, görünmez ve tam genişlikli harfler,
/// `'task'+'kill'` gibi birleştirmeler ve tırnaklar.
pub fn normalize_shell(command: &str) -> String {
    let folded: Vec<char> = command
        .chars()
        .map(|c| match c {
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
            '\u{3000}' => ' ',
            _ => c,
        })
        .flat_map(char::to_lowercase)
        .filter(|c| {
            !matches!(
                c,
                '`' | '^' | '\0' | '\u{307}' | '\u{200B}'..='\u{200D}' | '\u{2060}' | '\u{FEFF}' | '\u{AD}'
            )
        })
        .collect();
    let is_quote = |c: &char| matches!(c, '\'' | '"');
    let skip_spaces = |mut i: usize| {
        while folded.get(i).is_some_and(|c| c.is_whitespace()) {
            i += 1;
        }
        i
    };
    let mut out = String::with_capacity(folded.len());
    let mut i = 0;
    while let Some(c) = folded.get(i) {
        i += 1;
        if !is_quote(c) {
            out.push(*c);
            continue;
        }
        let plus = skip_spaces(i);
        if folded.get(plus) == Some(&'+') {
            let next = skip_spaces(plus + 1);
            if folded.get(next).is_some_and(is_quote) {
                i = next + 1;
            }
        }
    }
    out
}

/// `cd C:\...\Minus` hedef değildir; Minus klasöründe çalışan komutlar yanlışlıkla engellenmesin.
fn without_directory_changes(command: &str) -> String {
    command
        .split([';', '\n', '&'])
        .filter(|part| {
            let verb = part.split_whitespace().next().unwrap_or_default().to_ascii_lowercase();
            !matches!(verb.as_str(), "cd" | "chdir" | "sl" | "set-location" | "pushd" | "push-location")
        })
        .collect::<Vec<_>>()
        .join(" ; ")
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '-' | '_')
}

fn is_kill_command(command: &str, normalized: &str) -> bool {
    let has = |text: &str, word: &str| text.split(|c| !is_word(c)).any(|token| token == word);
    if KILL_TOKENS.iter().any(|verb| has(normalized, verb))
        || normalized.contains(".kill(")
        || normalized.contains(".terminate(")
        || (has(normalized, "wmic") && has(normalized, "delete"))
        || (has(normalized, "terminate")
            && ["wmic", "invoke-cimmethod", "invoke-wmimethod", "icim", "iwmi"].iter().any(|w| has(normalized, w)))
    {
        return true;
    }
    // `kill` günlük bir sözcüktür: `git commit -m "kill the minus bug"` bir kapatma komutu değildir.
    has(&normalize_shell(&without_quoted_text(command)), "kill")
}

fn without_quoted_text(command: &str) -> String {
    let mut out = String::with_capacity(command.len());
    let mut open: Option<char> = None;
    for c in command.chars() {
        match open {
            Some(quote) if c == quote => open = None,
            Some(_) => {}
            None if matches!(c, '\'' | '"') => {
                open = Some(c);
                out.push(' ');
            }
            None => out.push(c),
        }
    }
    out
}

/// Süreç adı hedef alınıyor mu? `minus.exe`, `C:\x\minus.exe`, `minu*`, `*\minus\*` evet;
/// `terminus`, `strata_mgr.rs` ve `Minus\src\a.rs` gibi klasör parçaları hayır.
fn names_image(normalized: &str, image: &str) -> bool {
    let is_part = |c: char| is_word(c) || matches!(c, '*' | '?');
    let mut rest = normalized;
    while let Some(start) = rest.find(is_part) {
        let token_and_tail = &rest[start..];
        let len = token_and_tail.find(|c| !is_part(c)).unwrap_or(token_and_tail.len());
        let (token, tail) = token_and_tail.split_at(len);
        rest = tail;
        let hit = if token.contains(['*', '?']) {
            token.chars().filter(|c| is_word(*c)).count() >= 3 && glob_matches(token.as_bytes(), image.as_bytes())
        } else {
            token == image
        };
        let is_folder = tail
            .strip_prefix(['\\', '/'])
            .is_some_and(|after| after.starts_with(|c: char| is_word(c) || c == '.'));
        if hit && !is_folder {
            return true;
        }
    }
    false
}

fn glob_matches(pattern: &[u8], text: &[u8]) -> bool {
    match (pattern.first(), text.first()) {
        (None, None) => true,
        (Some(b'*'), _) => {
            glob_matches(&pattern[1..], text) || (!text.is_empty() && glob_matches(pattern, &text[1..]))
        }
        (Some(b'?'), Some(_)) => glob_matches(&pattern[1..], &text[1..]),
        (Some(a), Some(b)) if a == b => glob_matches(&pattern[1..], &text[1..]),
        _ => false,
    }
}

/// Tek başına duran sayılar; `v4242`, `1.4242` veya `log_4242.txt` PID sayılmaz.
fn numbers(text: &str) -> impl Iterator<Item = u32> {
    text.split(|c: char| !(is_word(c) || c == '.')).filter_map(|token| token.parse().ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_every_way_of_naming_protected_processes() {
        let guard = SelfKillGuard::default();
        for command in [
            "taskkill /F /IM llama-server.exe",
            "spps -Name strata",
            "tskill minus",
            "ta`skkill /F /IM mi`nus.exe",
            "& ('task'+'kill') /F /IM ('mi'+'nus.exe')",
            "task^kill /F /IM llama^-server.exe",
            "KİLL -Name minus",
            "ta\u{200B}skkill /IM strata-server.exe",
            "\u{FF4B}\u{FF49}\u{FF4C}\u{FF4C} -Name minus",
            r"taskkill /F /IM C:\Users\x\minus.exe",
            "taskkill /F /IM minus*.exe",
            "Stop-Process -Name *minus* -Force",
            "taskkill /F /IM minu*",
            "Stop-Process -Name mi?us",
            "Stop-Process -Name llama* -Force",
            r"Get-Process | ? Path -like '*\Minus\*' | Stop-Process",
            "(Get-Process -Name cloudflared).Kill()",
            r#"Invoke-CimMethod -ClassName Win32_Process -MethodName "Terminate" -Filter "Name='minus.exe'""#,
            "wmic process where name='minus.exe' delete",
        ] {
            assert!(guard.check_shell_command(command).is_err(), "{command}");
        }
    }

    #[test]
    fn leaves_everyday_commands_alone() {
        let guard = SelfKillGuard::default();
        for command in [
            r"dir C:\Users",
            "echo llama-server status",
            "taskkill /F /IM terminus.exe",
            "Stop-Process -Name minuscule -Force",
            "taskkill /F /IM note*.exe",
            r"cd C:\Users\x\Minus; Stop-Process -Name node",
            r"Set-Location C:\Users\x\Minus && taskkill /IM node.exe",
            r"taskkill /IM node.exe; Get-Content C:\Users\x\Minus\src\strata_mgr.rs",
            r#"git commit -m "kill the minus bug""#,
            r#"Get-Process minus | Select-Object Id"#,
        ] {
            assert!(guard.check_shell_command(command).is_ok(), "{command}");
        }
    }

    #[test]
    fn protects_registered_pids_and_whoever_holds_the_ports() {
        let guard = SelfKillGuard::default();
        let kill = |pid: u32| guard.check_shell_command(&format!("Stop-Process -Id {pid} -Force"));
        assert!(kill(std::process::id()).is_err());
        assert!(kill(4_242_424).is_ok());
        guard.protect_pid(4_242_424);
        assert!(kill(4_242_424).is_err());
        assert!(guard.check_shell_command("taskkill /PID:4242424 /F").is_err());
        assert!(guard.check_shell_command("Stop-Process -Name node; type log_4242424.txt").is_ok());
        guard.unprotect_pid(4_242_424);
        assert!(kill(4_242_424).is_ok());

        guard.protect_ports([47831]);
        let by_port = "Stop-Process -Id (Get-NetTCPConnection -LocalPort 47831).OwningProcess";
        assert!(guard.check_shell_command(by_port).is_err());
        assert!(guard.check_shell_command(&by_port.replace("47831", "3000")).is_ok());
    }
}

//! Modelin komutlarını çalıştıran PowerShell sürecini kurar: PowerShell 7 varsa onu, yoksa Windows PowerShell 5.1'i kullanır.
//! Komutun gerçek çıkış kodunu korur (stderr'e yazan başarılı `cargo` hata sayılmaz, `cargo ... | Out-File; "bitti"` hatayı gizlemez).

use minus_tools::hooks::{SCRIPT_HEAD, SCRIPT_TAIL};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::OnceLock;

/// PowerShell 7+ kullanılabilir mi (süreç ömründe bir kez denenir).
pub(crate) fn has_pwsh() -> bool {
    static PWSH: OnceLock<bool> = OnceLock::new();
    *PWSH.get_or_init(|| {
        let mut c = Command::new("pwsh.exe");
        c.args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", "exit $PSVersionTable.PSVersion.Major"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        hide_window(&mut c);
        c.status().ok().and_then(|s| s.code()).is_some_and(|major| major >= 7)
    })
}

/// Komutların gerçekten çalıştığı kabuk; model olmayan bir sürümün sözdizimini yazmasın diye araç açıklamasında geçer.
pub(crate) fn dialect() -> &'static str {
    if has_pwsh() {
        "PowerShell 7"
    } else {
        "Windows PowerShell 5.1 (no `&&`, `||`, `?:`, `??`, `Start-Process -Environment`; use `;`, `if ($?) { }`, `$env:X='...'`)"
    }
}

/// Windows bir komut satırında 32.767 harften fazlasını kabul etmez; model anlamsız bir sistem hatası yerine yolu görür.
pub(crate) fn too_long(script: &str) -> Option<String> {
    let length = script.encode_utf16().count() + script.matches('"').count();
    (length > 31_000).then(|| format!("Error: the command is too long ({length} characters, Windows allows about 31000). Save it with write_file as a .ps1 file and run that file."))
}

fn hide_window(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(minus_core::CREATE_NO_WINDOW);
    }
}

fn wrap_script(command: &str, pwsh: bool) -> String {
    let setup = if pwsh {
        // PowerShell 7'nin kısa hata biçimi kimlik taşımaz ve başka çıktıdan ayırt edilemez; eski biçim her hatayı işaretler.
        "$global:ErrorView='NormalView'; $PSStyle.OutputRendering='PlainText'; $ProgressPreference='SilentlyContinue'; "
    } else {
        "$ProgressPreference='SilentlyContinue'; "
    };
    // 5.1'de `2>&1` başarılı yerel komutta da $? değerini düşürür; orada yalnızca yerel çıkış koduna güvenilir.
    let cmdlet_failure = if pwsh {
        "if (-not $__minus_ok) { exit 1 }"
    } else {
        "if (-not $__minus_ok -and $null -eq $LASTEXITCODE) { exit 1 }"
    };
    format!(
        "{SCRIPT_HEAD}[Text.Encoding]::UTF8; $OutputEncoding=[Text.Encoding]::UTF8; {setup}$global:LASTEXITCODE=$null; {command}\n\
         $__minus_ok=$?; if ($LASTEXITCODE) {{ exit $LASTEXITCODE }}; {cmdlet_failure}{SCRIPT_TAIL}"
    )
}

/// Çıktısı borulanmış, penceresiz PowerShell komutu hazırlar.
pub(crate) fn command(script: &str, cwd: &Path, sid: Option<&str>) -> Command {
    let pwsh = has_pwsh();
    let mut cmd = Command::new(if pwsh { "pwsh.exe" } else { "powershell.exe" });
    cmd.args(["-NoLogo", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command"])
        .arg(wrap_script(script, pwsh))
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if pwsh {
        // PowerShell 7 hatalarını `PlainText` ayarında bile renk kodlarıyla yazar; kodlar modele gürültü olarak gider.
        cmd.env("TERM", "dumb");
    }
    if let Some(s) = sid.filter(|v| !v.trim().is_empty()) {
        cmd.env("MINUS_SESSION_ID", s);
    }
    hide_window(&mut cmd);
    cmd
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(script: &str, exe: &str, pwsh: bool) -> (i32, String) {
        let out = Command::new(exe)
            .args(["-NoProfile", "-NonInteractive", "-Command"])
            .arg(wrap_script(script, pwsh))
            .stdin(Stdio::null())
            .output()
            .unwrap();
        (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    #[test]
    fn a_command_windows_cannot_start_names_the_way_out() {
        assert!(too_long(&"x".repeat(30_000)).is_none());
        assert!(too_long(&"ğ\"".repeat(11_000)).is_some_and(|e| e.contains("write_file")));
    }

    #[test]
    fn exit_codes_reflect_the_real_command_on_both_shells() {
        let mut shells = vec![("powershell.exe", false)];
        if has_pwsh() {
            shells.push(("pwsh.exe", true));
        }
        for (exe, pwsh) in shells {
            let r = |s: &str| run(s, exe, pwsh).0;
            assert_eq!(r(r#"cmd /c "echo ok & echo ilerleme 1>&2 & exit 0" 2>&1 | Select-Object -Last 5"#), 0, "{exe} stderr'li başarı");
            assert_eq!(r(r#"cmd /c "echo x & exit 101" 2>&1 | Out-Null; "bitti""#), 101, "{exe} gizlenen hata");
            assert_eq!(r(r#"cmd /c "exit 7""#), 7, "{exe}");
            assert_eq!(r("Get-Item C:\\yok_boyle_bir_yol_123"), 1, "{exe} cmdlet hatası");
            assert_eq!(r("Write-Output 'a' # yorum"), 0, "{exe} sondaki yorum");
            assert_eq!(r("exit 3"), 3, "{exe}");
            let (_, errors) = run("function Frobnicate-Thing { [CmdletBinding()]param() Write-Error 'bozuldu' }; Frobnicate-Thing 2>&1 | Out-String; 'son'", exe, pwsh);
            assert!(errors.contains("FullyQualifiedErrorId"), "{exe} hata kimliğini yazmalı: {errors}");
            assert_eq!(run("Write-Output 'ığüşİ'", exe, pwsh), (0, "ığüşİ".to_string()), "{exe} UTF-8");
        }
    }
}

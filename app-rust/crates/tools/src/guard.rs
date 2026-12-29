    const BLOCKED_PATTERNS: &[&str] = &[
        "rm -rf /",
        "rm -rf /*",
        "format c:",
        "format d:",
        "diskpart",
        "bcdedit",
        "clear-disk",
        "remove-partition",
        "vssadmin delete shadows",
        "wbadmin delete",
        "cipher /w:",
        "stop-computer",
        "restart-computer",
        "reg delete hklm",
        "reg delete \"hklm",
        "remove-item -recurse -force c:\\",
        "del /s /q c:\\",
        "rd /s /q c:\\",
    ];

    const KILL_VERBS: &[&str] = &[
        "stop-process",
        "spps",
        "taskkill",
        "tskill",
        "pskill",
        "pkill",
        "killall",
        ".kill(",
        "remove-ciminstance",
    ];

    const DELETE_MOVE_VERBS: &[&str] = &[
        "remove-item",
        "ri ",
        "rm ",
        "del ",
        "erase ",
        "rd ",
        "rmdir ",
        "move-item",
        "mi ",
        "mv ",
        "move ",
    ];

    const MODEL_PORT: &str = "18081";
    const STRATA_PORT: &str = "47831";
    const STRATA_ENGINE_PORT: &str = "18500";

    const POSIX_HINTS: &[(&str, &str)] = &[
        ("grep", "Select-String"),
        ("head", "Select-Object -First N"),
        ("tail", "Select-Object -Last N"),
        ("wc", "Measure-Object -Line"),
        ("cat", "Get-Content"),
        ("which", "Get-Command"),
        ("touch", "New-Item"),
        ("sed", "-replace"),
        ("export", "$env:AD = ..."),
        ("ls", "Get-ChildItem"),
    ];

    fn contains_word(hay: &str, word: &str) -> bool {
        if word.is_empty() {
            return false;
        }
        let bytes = hay.as_bytes();
        let wlen = word.len();
        let mut start = 0;
        while let Some(pos) = hay[start..].find(word) {
            let idx = start + pos;
            let before_ok =
                idx == 0 || !(bytes[idx - 1].is_ascii_alphanumeric() || bytes[idx - 1] == b'_');
            let after_idx = idx + wlen;
            let after_ok = after_idx >= bytes.len()
                || !(bytes[after_idx].is_ascii_alphanumeric() || bytes[after_idx] == b'_');
            if before_ok && after_ok {
                return true;
            }
            start = idx + wlen;
        }
        false
    }

    /// `koruma.py` karşılığı: kendi model sunucusunu (`strata` / `llama-server`, port `47831`/`18500`/`18081`) kapatan komutları reddeder.
    pub fn check_llama_protection(cmd: &str) -> Result<(), String> {
        let low = cmd.to_lowercase();
        let has_kill = KILL_VERBS.iter().any(|k| low.contains(k))
            || contains_word(&low, "kill")
            || contains_word(&low, "terminate")
            || (contains_word(&low, "wmic") && contains_word(&low, "delete"));
        if !has_kill {
            return Ok(());
        }
        if low.contains("llama")
            || low.contains("strata")
            || low.contains("minus")
            || low.contains("qwen4-hiz-rust")
            || low.contains("whisper-server")
            || low.contains("audiocpp_server")
            || low.contains("audiocpp-server")
            || low.contains("docker-agent")
            || low.contains("cloudflared")
            || low.contains("embed-server")
        {
            return Err(
                "ENGELLENDI: komut model sunucusunu veya Jarvis ana surecini kapatiyor. Kapatirsan sohbet kopar.".to_string(),
            );
        }
        for port in [STRATA_PORT, STRATA_ENGINE_PORT, MODEL_PORT] {
            if contains_word(&low, port) {
                return Err(format!(
                    "ENGELLENDI: komut model portunu ({port}) tutan sureci kapatiyor. Kapatirsan sohbet kopar."
                ));
            }
        }
        Ok(())
    }

    /// `kabuk_denetim.py` karşılığı: Unity `OyunStudyo\projeler\*\Assets` altında kabukla silme/taşıma engellenir.
    pub fn check_unity_assets_violation(cmd: &str) -> Result<(), String> {
        let low = cmd.to_lowercase().replace('/', "\\");
        let is_del_move = DELETE_MOVE_VERBS.iter().any(|v| low.contains(v))
            || low.contains("deletefile")
            || low.contains("deletedirectory")
            || low.contains("io.file]::delete")
            || low.contains("io.directory]::delete")
            || low.contains("io.file]::move")
            || low.contains("io.directory]::move");
        if is_del_move && low.contains("oyunstudyo\\projeler\\") && low.contains("\\assets") {
            return Err(
                "KOMUT CALISTIRILMADI: Unity projesinin Assets klasorunde kabukla silme/tasima yapilmaz: yaninda .meta kalir, Unity klasoru geri kurar. Unity aracini kullan: manage_asset (delete/move)."
                    .to_string(),
            );
        }
        Ok(())
    }

    /// İlk kelimesi POSIX komutu ise Windows PowerShell karşılığını önerir.
    pub fn posix_hint(cmd: &str) -> Option<String> {
        let first = cmd.split_whitespace().next()?.to_lowercase();
        for (posix, ps) in POSIX_HINTS {
            if first == *posix {
                return Some(format!("{posix} yerine {ps}"));
            }
        }
        None
    }

    fn normalize_obfuscation(cmd: &str) -> String {
        // PowerShell backtick (`), cmd caret (^), Türkçe İ birleştirme noktası (\u{0307}),
        // NUL baytı ve tırnaklı string birleştirmelerini ('task'+'kill', i""ex) temizle.
        let folded: String = cmd
            .to_lowercase()
            .chars()
            .filter(|&c| c != '`' && c != '^' && c != '\u{0307}' && c != '\0')
            .collect();
        let chars: Vec<char> = folded.chars().collect();
        let mut unquoted = String::with_capacity(folded.len());
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            if c == '\'' || c == '"' {
                let mut j = i + 1;
                while j < chars.len() && chars[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < chars.len() && chars[j] == '+' {
                    j += 1;
                    while j < chars.len() && chars[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    if j < chars.len() && (chars[j] == '\'' || chars[j] == '"') {
                        i = j + 1;
                        continue;
                    }
                }
                i += 1;
                continue;
            }
            unquoted.push(c);
            i += 1;
        }
        unquoted
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn has_encoded_command_flag(norm: &str) -> bool {
        let has_ps = contains_word(norm, "powershell") || contains_word(norm, "pwsh");
        for tok in norm.split_whitespace() {
            let t = tok.trim_end_matches(':');
            if matches!(
                t,
                "-ec"
                    | "-enc"
                    | "-enco"
                    | "-encod"
                    | "-encode"
                    | "-encoded"
                    | "-encodedc"
                    | "-encodedco"
                    | "-encodedcom"
                    | "-encodedcomm"
                    | "-encodedcomma"
                    | "-encodedcomman"
                    | "-encodedcommand"
                    | "/enc"
                    | "/encodedcommand"
            ) {
                return true;
            }
            if has_ps && matches!(t, "-e" | "-en" | "/e") {
                return true;
            }
        }
        false
    }

    pub fn check_command(cmd: &str) -> Result<(), String> {
        let low = cmd.to_lowercase();
        let norm = normalize_obfuscation(cmd);
        for pat in BLOCKED_PATTERNS {
            if low.contains(pat) || norm.contains(pat) {
                return Err(format!("Güvenlik guard tarafından engellendi: '{pat}'"));
            }
        }
        // EncodedCommand / dinamik ScriptBlock / IEX / FromBase64String gizleme baypaslarını engelle
        if has_encoded_command_flag(&norm) {
            return Err("Güvenlik guard: şifrelenmiş PowerShell (-EncodedCommand/-enc) çalıştırması engellendi.".to_string());
        }
        let has_dyn_builder = norm.contains(" -f ")
            || norm.contains("-join")
            || norm.contains('+')
            || contains_word(&norm, "gal")
            || norm.contains("get-alias")
            || contains_word(&norm, "gcm")
            || norm.contains("get-command");
        let has_call_paren = norm.contains("& (")
            || norm.contains("&(")
            || norm.contains(". (")
            || norm.contains(".(");
        let has_call_var = norm.contains("& $")
            || norm.contains("&$")
            || norm.contains(". $")
            || norm.contains(".$");
        if contains_word(&norm, "iex")
            || norm.contains("invoke-expression")
            || contains_word(&norm, "icm")
            || norm.contains("invoke-command")
            || norm.contains("scriptblock]::create")
            || norm.contains("powershell]::create")
            || norm.contains(".invokescript(")
            || norm.contains("newscriptblock(")
            || norm.contains("expandstring(")
            || (norm.contains("frombase64string")
                && (norm.contains(".invoke(")
                    || norm.contains("| &")
                    || has_call_paren
                    || has_call_var
                    || norm.contains("invoke-command")
                    || contains_word(&norm, "icm")
                    || norm.contains("start-process")
                    || contains_word(&norm, "saps")))
            || ((has_call_paren || has_call_var) && (has_dyn_builder || norm.contains(';')))
        {
            return Err("Güvenlik guard: dinamik kod değerlendirme (IEX / Invoke-Expression / Invoke-Command / ScriptBlock::Create / dinamik çağrı) engellendi.".to_string());
        }
        // Minus sır ve kimlik doğrulama dosyalarının PowerShell üzerinden okunmasını/değiştirilmesini engelle
        // (yol öneki olmadan veya joker karakterle erişim dahil)
        let norm_slash = norm.replace('/', "\\");
        if [
            "auth.json",
            "auth.jso",
            "cloud-providers.json",
            "cloud-providers.",
            "embed-config.json",
            "embed-config.",
        ]
        .iter()
        .any(|secret| norm_slash.contains(secret))
            || norm_slash.contains("data\\*.json")
            || norm_slash.contains("\\data\\*.json")
        {
            return Err("Güvenlik guard: korumalı sır veya kimlik doğrulama dosyasına kabuk erişimi engellendi.".to_string());
        }
        // Bayrak sırası veya tırnak kullanımı değiştirilmiş kök/sistem/kullanıcı profili silme komutlarını yakala
        if (norm.contains("remove-item")
            || contains_word(&norm, "ri")
            || contains_word(&norm, "rm")
            || contains_word(&norm, "del")
            || contains_word(&norm, "erase")
            || contains_word(&norm, "rd")
            || contains_word(&norm, "rmdir"))
            && (norm.contains("-recurse")
                || contains_word(&norm, "-r")
                || norm.contains("/s"))
        {
            let targets_root_or_system = norm.contains("$env:systemdrive")
                || norm.contains("$env:windir")
                || norm.contains("%windir%")
                || norm.contains("$env:userprofile")
                || norm.contains("%userprofile%")
                || ["c:\\", "c:/", "d:\\", "d:/", "e:\\", "e:/"].iter().any(|drive| {
                    if let Some(after) = norm.split(drive).nth(1) {
                        let trimmed_after = after.trim_start();
                        trimmed_after.is_empty()
                            || trimmed_after.starts_with('*')
                            || trimmed_after.starts_with('-')
                            || trimmed_after.starts_with('/')
                            || trimmed_after.starts_with("windows")
                            || trimmed_after.starts_with("users")
                            || trimmed_after.starts_with("program files")
                    } else {
                        false
                    }
                });
            if targets_root_or_system {
                return Err("Güvenlik guard: kök/sistem/kullanıcı dizini özyinelemeli silme komutu engellendi.".to_string());
            }
        }
        check_llama_protection(&norm)?;
        check_unity_assets_violation(&norm)?;
        Ok(())
    }

#[cfg(test)]
mod guard_audit_tests {
    use super::*;

    #[test]
    fn blocks_rm_rmdir_and_dynamic_invocation_bypasses() {
        assert!(check_command(r"rm -Recurse -Force C:\").is_err());
        assert!(check_command(r"rmdir /s /q C:\").is_err());
        assert!(check_command(r"erase /s /q C:\windows").is_err());
        assert!(check_command(r"Remove-Item -Recurse -Force $env:USERPROFILE").is_err());
        assert!(check_command(r"rd /s /q C:\Users\serve").is_err());
        assert!(check_command(r#"$a='task'; $b='kill'; & ($a+$b) /f /im llama-server.exe"#).is_err());
        assert!(check_command(r#"$a='task'; $b='kill'; $c=$a+$b; & $c /f /im llama-server.exe"#).is_err());
        assert!(check_command(r#"& ("{0}{1}" -f 'Remove-','Item') -Recurse -Force C:\"#).is_err());
        assert!(check_command(r"Invoke-Command -ScriptBlock { whoami }").is_err());
        assert!(check_command(r"Get-Content C:\Users\serve\Minus\data\auth.json").is_err());
        assert!(check_command(r"cd data; Get-Content auth.json").is_err());
        assert!(check_command(r"Get-Content data\*.json").is_err());
        assert!(check_command(r"Get-Content .\data\auth.jso*").is_err());
        assert!(check_command(r"Get-Content data\cloud-providers.*").is_err());
        assert!(check_command(r"cat data/cloud-providers.json").is_err());
        assert!(check_command(r#"&("{0}{1}" -f 'Remove-','Item') -Recurse -Force C:\"#).is_err());
        assert!(check_command(r#"$a='tas'; $b='kkill'; $c=$a+$b; &$c /f /im llama-server.exe"#).is_err());
        assert!(check_command(r#"$ExecutionContext.InvokeCommand.NewScriptBlock("whoami")"#).is_err());
        assert!(check_command(r"$ExecutionContext.InvokeCommand.InvokeScript('whoami')").is_err());
        assert!(check_command(r"[PowerShell]::Create().AddScript('whoami').Invoke()").is_err());
        assert!(check_command("Get-ChildItem src").is_ok());
        assert!(check_command("git status").is_ok());
    }
}
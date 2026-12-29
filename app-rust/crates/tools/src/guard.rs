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
        if contains_word(&norm, "iex")
            || norm.contains("invoke-expression")
            || norm.contains("scriptblock]::create")
            || (norm.contains("frombase64string")
                && (norm.contains(".invoke(") || norm.contains("| &") || norm.contains("& (")))
        {
            return Err("Güvenlik guard: dinamik kod değerlendirme (IEX / Invoke-Expression / ScriptBlock::Create) engellendi.".to_string());
        }
        // Bayrak sırası veya tırnak kullanımı değiştirilmiş kök/sistem dizini silme komutlarını yakala
        if (norm.contains("remove-item") || norm.contains("ri ") || norm.contains("del ") || norm.contains("rd "))
            && (norm.contains("-recurse") || norm.contains("/s"))
        {
            let targets_root_or_system = norm.contains("$env:systemdrive")
                || ["c:\\", "c:/", "d:\\", "d:/"].iter().any(|drive| {
                    if let Some(after) = norm.split(drive).nth(1) {
                        let trimmed_after = after.trim_start();
                        trimmed_after.is_empty()
                            || trimmed_after.starts_with('*')
                            || trimmed_after.starts_with('-')
                            || trimmed_after.starts_with('/')
                            || trimmed_after.starts_with("windows")
                    } else {
                        false
                    }
                });
            if targets_root_or_system {
                return Err("Güvenlik guard: kök/sistem dizini özyinelemeli silme komutu engellendi.".to_string());
            }
        }
        check_llama_protection(&norm)?;
        check_unity_assets_violation(&norm)?;
        Ok(())
    }
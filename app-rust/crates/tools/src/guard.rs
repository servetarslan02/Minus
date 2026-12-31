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
        let wlen = word.len();
        let mut start = 0;
        while let Some(pos) = hay[start..].find(word) {
            let idx = start + pos;
            let before_ok = match hay[..idx].chars().next_back() {
                None => true,
                Some(c) => !(c.is_alphanumeric() || c == '_'),
            };
            let after_idx = idx + wlen;
            let after_ok = match hay[after_idx..].chars().next() {
                None => true,
                Some(c) => !(c.is_alphanumeric() || c == '_'),
            };
            if before_ok && after_ok {
                return true;
            }
            start = idx + wlen;
        }
        false
    }

    /// `koruma.py` karşılığı: kendi model sunucusunu (`strata` / `llama-server`, port `47831`/`18500`/`18081`) kapatan komutları reddeder.
    fn strip_quoted_literals(s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        let mut in_single = false;
        let mut in_double = false;
        let mut prev_bs = false;
        for ch in s.chars() {
            if in_single {
                if ch == '\'' {
                    in_single = false;
                    out.push(' ');
                }
                continue;
            }
            if in_double {
                if ch == '"' && !prev_bs {
                    in_double = false;
                    out.push(' ');
                }
                prev_bs = ch == '\\' && !prev_bs;
                continue;
            }
            if ch == '\'' {
                in_single = true;
                out.push(' ');
            } else if ch == '"' {
                in_double = true;
                prev_bs = false;
                out.push(' ');
            } else {
                out.push(ch);
            }
        }
        out
    }

    pub fn check_llama_protection(cmd: &str) -> Result<(), String> {
        let low = normalize_obfuscation(cmd);
        let unquoted = normalize_obfuscation(&strip_quoted_literals(cmd));
        let has_kill = KILL_VERBS.iter().any(|k| low.contains(k))
            || contains_word(&unquoted, "kill")
            || contains_word(&unquoted, "terminate")
            || (contains_word(&unquoted, "wmic") && contains_word(&unquoted, "delete"));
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

    fn has_unity_assets_target(low_backslash: &str) -> bool {
        if low_backslash.contains("oyunstudyo\\projeler\\") && low_backslash.contains("\\assets") {
            return true;
        }
        const UNITY_MARKERS: &[&str] = &[
            ".meta",
            ".cs",
            ".prefab",
            ".unity",
            ".asset",
            ".mat",
            "\\scripts\\",
            "\\prefabs\\",
            "\\scenes\\",
            "\\materials\\",
        ];
        // Göreli Unity Assets yolları (`Assets\...`, `.\Assets\...`, `..\Assets\...`, `Assets`)
        // Web/UI derleme klasörleri (`ui-dist\assets`, `public\assets`) yanlış pozitif üretmemeli
        for raw_tok in low_backslash.split_whitespace() {
            let tok = raw_tok.trim_matches(|c: char| matches!(c, '"' | '\'' | ';' | ',' | ')' | '('));
            let clean = tok
                .trim_start_matches(".\\")
                .trim_start_matches("..\\");
            if clean == "assets" || clean.starts_with("assets\\") {
                return true;
            }
            if clean.contains("\\assets\\")
                && UNITY_MARKERS.iter().any(|m| clean.contains(m))
            {
                return true;
            }
        }
        false
    }

    /// `kabuk_denetim.py` karşılığı: Unity `Assets` altında (mutlak veya göreli) kabukla silme/taşıma engellenir.
    pub fn check_unity_assets_violation(cmd: &str) -> Result<(), String> {
        let low = cmd.to_lowercase().replace('/', "\\");
        let has_robocopy_destructive = contains_word(&low, "robocopy")
            && low.split_whitespace().any(|raw_tok| {
                let t = raw_tok.trim_matches(|c: char| matches!(c, '"' | '\'' | ';'));
                matches!(t, "\\mov" | "\\move" | "\\mir" | "\\purge")
            });
        let has_xcopy = contains_word(&low, "xcopy");
        let has_short_del_move = ["ri", "rm", "del", "erase", "rd", "rmdir", "mi", "mv", "move"]
            .iter()
            .any(|v| contains_word(&low, v));
        let is_del_move = DELETE_MOVE_VERBS.iter().any(|v| low.contains(v))
            || has_short_del_move
            || has_robocopy_destructive
            || has_xcopy
            || low.contains("deletefile")
            || low.contains("deletedirectory")
            || low.contains("io.file]::delete")
            || low.contains("io.directory]::delete")
            || low.contains("io.file]::move")
            || low.contains("io.directory]::move");
        if is_del_move && has_unity_assets_target(&low) {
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

    fn fold_fullwidth_char(c: char) -> char {
        match c {
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
            '\u{3000}' => ' ',
            _ => c,
        }
    }

    fn normalize_obfuscation(cmd: &str) -> String {
        // PowerShell backtick (`), cmd caret (^), Türkçe İ birleştirme noktası (\u{0307}),
        // sıfır genişlikli Unicode (ZWSP/ZWNJ/ZWJ/WJ/BOM/SHY), tam genişlikli ASCII (FF01..FF5E),
        // NUL baytı ve tırnaklı string birleştirmelerini ('task'+'kill', i""ex) temizle.
        let folded: String = cmd
            .chars()
            .map(fold_fullwidth_char)
            .flat_map(char::to_lowercase)
            .filter(|&c| {
                !matches!(
                    c,
                    '`' | '^'
                        | '\u{0307}'
                        | '\0'
                        | '\u{200B}'
                        | '\u{200C}'
                        | '\u{200D}'
                        | '\u{2060}'
                        | '\u{FEFF}'
                        | '\u{00AD}'
                )
            })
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
            let t = tok.split([':', '=']).next().unwrap_or(tok);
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
        let has_ps_call_op = |op: u8, follow: u8| -> bool {
            let b = norm.as_bytes();
            for i in 0..b.len() {
                if b[i] != op {
                    continue;
                }
                let boundary = i == 0
                    || matches!(b[i - 1], b' ' | b'\t' | b';' | b'|' | b'{' | b'(' | b'\n' | b'\r');
                if !boundary {
                    continue;
                }
                let mut j = i + 1;
                while j < b.len() && matches!(b[j], b' ' | b'\t') {
                    j += 1;
                }
                if j < b.len() && b[j] == follow {
                    return true;
                }
            }
            false
        };
        let has_call_paren = has_ps_call_op(b'&', b'(') || has_ps_call_op(b'.', b'(');
        let has_call_var = has_ps_call_op(b'&', b'$') || has_ps_call_op(b'.', b'$');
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
        // (yol öneki olmadan, joker karakter veya Windows 8.3 kısa adlarıyla erişim dahil)
        let norm_slash = norm.replace('/', "\\");
        let has_data_wildcard = norm_slash
            .split("data\\")
            .skip(1)
            .any(|after| {
                let tok = after.split_whitespace().next().unwrap_or(after);
                tok.contains('*') || tok.contains('?')
            });
        if [
            "auth.json",
            "auth.jso",
            "auth~1",
            "cloud-providers.json",
            "cloud-providers.",
            "cloud-~1",
            "embed-config.json",
            "embed-config.",
            "embed-~1",
            "data\\*",
            "\\data\\*",
            "data\\a*.json",
            "data\\c*.json",
            "data\\e*.json",
            "data\\?*.json",
            "data\\*.json",
            "\\data\\*.json",
        ]
        .iter()
        .any(|secret| norm_slash.contains(secret))
            || has_data_wildcard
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
                || contains_word(&norm, "-rec")
                || contains_word(&norm, "-recu")
                || contains_word(&norm, "-recur")
                || contains_word(&norm, "-recurs")
                || contains_word(&norm, "-r")
                || norm.contains("/s")
                || contains_word(&norm, "-rf")
                || contains_word(&norm, "-fr"))
            && has_protected_delete_target(&norm) {
                return Err("Güvenlik guard: kök/sistem/kullanıcı dizini özyinelemeli silme komutu engellendi.".to_string());
            }
        check_llama_protection(cmd)?;
        check_unity_assets_violation(&norm)?;
        Ok(())
    }

/// Komut dizgesi içindeki TÜM sürücü/yol geçişlerini ve ortam değişkenlerini tarayarak
/// kök, sistem veya kullanıcı profil dizinlerinin özyinelemeli silinmesini tespit eder.
fn has_protected_delete_target(norm: &str) -> bool {
    const ENV_TARGETS: &[&str] = &[
        "$env:systemdrive",
        "%systemdrive%",
        "$env:systemroot",
        "%systemroot%",
        "$env:windir",
        "%windir%",
        "$env:userprofile",
        "%userprofile%",
        "$env:programdata",
        "%programdata%",
        "$env:appdata",
        "%appdata%",
        "$env:localappdata",
        "%localappdata%",
        "$env:programfiles",
        "%programfiles%",
        "$home",
        "%homedrive%",
        "%homepath%",
    ];
    if ENV_TARGETS.iter().any(|t| norm.contains(t)) {
        return true;
    }

    // Tüm `[a-z]:\` , `[a-z]:/` ve çıplak `[a-z]:` / `[a-z]:*` geçişlerini incele (`..` normalize edilerek)
    let bytes = norm.as_bytes();
    let mut i = 0usize;
    while i + 1 < bytes.len() {
        let is_drive_sep = bytes[i].is_ascii_alphabetic() && bytes[i + 1] == b':';
        let boundary_ok = if i == 0 {
            true
        } else {
            let prev = bytes[i - 1];
            !prev.is_ascii_alphanumeric() && prev != b'_'
        };
        if is_drive_sep && boundary_ok {
            let next_b = bytes.get(i + 2).copied();
            // Çıplak sürücü (`C:`, `C:*`) kontrolü (örn. `rm -r C:`)
            if matches!(next_b, None | Some(b'*') | Some(b' ') | Some(b'\t') | Some(b'"') | Some(b'\'') | Some(b';') | Some(b',') | Some(b'|') | Some(b'&') | Some(b')')) {
                return true;
            }
            if matches!(next_b, Some(b'\\') | Some(b'/')) {
                let after = &norm[i + 3..];
                let token_end = after
                    .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ';' | ',' | '|' | '&' | ')'))
                    .unwrap_or(after.len());
                let raw_rel = after[..token_end].replace('/', "\\");
                // `..` segmentlerini normalize et (`C:\proje\..\Windows` bypass'ını kapat)
                let mut segs: Vec<&str> = Vec::new();
                for seg in raw_rel.split('\\') {
                    let s = seg.trim();
                    if s.is_empty() || s == "." {
                        continue;
                    }
                    if s == ".." {
                        segs.pop();
                    } else {
                        segs.push(s);
                    }
                }
                let first_seg = segs.first().copied().unwrap_or("");
                if segs.is_empty()
                    || first_seg.starts_with('*')
                    || matches!(
                        first_seg,
                        "windows"
                            | "users"
                            | "program files"
                            | "program files (x86)"
                            | "programdata"
                            | "appdata"
                            | "system32"
                            | "syswow64"
                            | "recovery"
                            | "boot"
                            | "efi"
                    )
                {
                    return true;
                }
                // "program files" boşluk içerdiği için token_end sonrasında "files" kontrolü
                let after_trimmed = after.trim_start_matches(['\\', '/']);
                if after_trimmed.starts_with("program files")
                    || after_trimmed.starts_with("program files (x86)")
                {
                    return true;
                }
                i += 3;
                continue;
            }
        }
        i += 1;
    }

    // POSIX kök veya ev dizini silme girişimleri: `rm -rf /`, `rm -rf /*`, `rm -rf ~`
    for tok in norm.split_whitespace() {
        let cleaned = tok.trim_matches(|c: char| matches!(c, '"' | '\'' | ';' | ','));
        if matches!(cleaned, "/" | "/*" | "~" | "~/" | "~\\") {
            return true;
        }
    }
    false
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

    #[test]
    fn blocks_multi_arg_drive_extended_prefix_and_env_delete_bypasses() {
        // P0-1: İlk argüman güvenli olsa bile ikinci argüman C:\Windows ise engellenmeli
        assert!(check_command(r"rm -Recurse -Force C:\proje\temp C:\Windows").is_err());
        assert!(check_command(r"Remove-Item -Recurse C:\proje\temp, C:\Windows\System32").is_err());
        // c/d/e dışı sürücüler (f:..z:)
        assert!(check_command(r"Remove-Item -Recurse C:\safe F:\").is_err());
        assert!(check_command(r"rm -r Z:\windows").is_err());
        // Extended-length Windows yolu
        assert!(check_command(r"rm -r \\?\C:\Windows").is_err());
        assert!(check_command(r"rd /s /q \\?\C:\").is_err());
        // Sistem ortam değişkenleri ve ProgramData/AppData
        assert!(check_command(r"Remove-Item -Recurse $env:SystemRoot").is_err());
        assert!(check_command(r"rd /s /q %SystemRoot%\Temp").is_err());
        assert!(check_command(r"rm -Recurse $env:ProgramData").is_err());
        assert!(check_command(r"rm -Recurse C:\ProgramData\Foo").is_err());
        assert!(check_command(r"rm -Recurse C:\AppData\Local").is_err());
        assert!(check_command(r"rm -rf /").is_err());
        assert!(check_command(r"rm -r -f /*").is_err());
        // `..` normalizasyon bypass'ları, çıplak sürücü, ev dizini ve PowerShell `-rec` kısaltmaları
        assert!(check_command(r"rm -Recurse C:\proje\..\Windows").is_err());
        assert!(check_command(r"rm -r C:\proje/../../Windows").is_err());
        assert!(check_command(r"rm -r C:\proje\..").is_err());
        assert!(check_command(r"Remove-Item -Rec C:\Windows").is_err());
        assert!(check_command(r"Remove-Item -Recu C:\Windows").is_err());
        assert!(check_command(r"Remove-Item -Recurs C:\Windows").is_err());
        assert!(check_command(r"rm -r C:").is_err());
        assert!(check_command(r"rm -r C:*").is_err());
        assert!(check_command(r"rm -r $HOME").is_err());
        assert!(check_command(r"rm -r ~").is_err());
        // Güvenli hedef hala izinli olmalı
        assert!(check_command(r"rm -Recurse C:\proje\temp").is_ok());
        assert!(check_command(r"Remove-Item -Recurse C:\Users_backup_test\cache").is_ok());
    }

    // === Paket 02 P2 Regresyon & Yıkıcı Testler (#11, #12) ===

    #[test]
    fn p2_11_normalize_obfuscation_zero_width_fullwidth_and_turkish_word_boundaries() {
        // Sıfır genişlikli Unicode gizleme bypass'ları engellenmeli
        assert!(check_command("i\u{200B}ex 'whoami'").is_err());
        assert!(check_command("r\u{200D}m -rf /").is_err());
        assert!(check_command("\u{FEFF}ta\u{200C}skkill /F /IM minus.exe").is_err());
        // Tam genişlikli (fullwidth) ASCII gizleme bypass'ları engellenmeli
        assert!(check_command("\u{FF49}\u{FF45}\u{FF58} 'whoami'").is_err()); // ｉｅｘ
        assert!(check_command("\u{FF52}\u{FF4D} -rf /").is_err()); // ｒｍ

        // Türkçe Unicode harfleriyle bitişik kelimelerde contains_word yanlış pozitif üretmemeli
        assert!(!contains_word("çrm dosya.txt", "rm"));
        assert!(!contains_word("şkill komutu", "kill"));
        assert!(!contains_word("riş aracı", "ri"));
        assert!(contains_word("echo çrm; rm dosya.txt", "rm"));
    }

    #[test]
    fn t2_10_p2_1_check_llama_protection_blocks_obfuscated_commands() {
        assert!(check_llama_protection("ta`skkill /F /IM l\u{200B}lama-server.exe").is_err());
        assert!(check_llama_protection("Stop-Process -Name st^rata -Force").is_err());
        assert!(check_llama_protection("\u{FF4B}\u{FF49}\u{FF4C}\u{FF4C} 47831").is_err());
        assert!(check_llama_protection("echo llama-server status").is_ok());
    }

    #[test]
    fn p2_12_unity_assets_guard_blocks_relative_paths_and_robocopy_xcopy() {
        // Göreli Unity Assets yolları engellenmeli
        assert!(check_command(r"Remove-Item Assets\Scripts\Player.cs").is_err());
        assert!(check_command(r"del .\Assets\Prefabs\Hero.prefab").is_err());
        assert!(check_command("rm -rf Assets/Scenes").is_err());
        assert!(check_command(r"mv ..\Assets\Old.mat ..\Assets\New.mat").is_err());
        // robocopy /MIR /MOVE /PURGE ve xcopy engellenmeli
        assert!(check_command(r"robocopy /MIR C:\empty C:\OyunStudyo\projeler\Demo\Assets").is_err());
        assert!(check_command(r"robocopy /MOVE Assets\Art C:\backup").is_err());
        assert!(check_command(r"xcopy /S /Y Assets\Scripts C:\backup").is_err());
        // Alakasız klasör adları, web derleme assets'leri ve salt okuma komutları engellenmemeli
        assert!(check_command(r"Remove-Item my_assets_backup\old.txt").is_ok());
        assert!(check_command(r"Remove-Item -Recurse ui-dist\assets").is_ok());
        assert!(check_command(r"rm -rf public/assets/logo.png").is_ok());
        assert!(check_command(r"robocopy C:\src C:\dst\moving\file").is_ok());
        assert!(check_command(r"Get-ChildItem Assets\Scripts").is_ok());
        // Unity işaretçili alt yollar ve sekme/kısa fiil kombinasyonları engellenmeli
        assert!(check_command("rm\tAssets\\Scripts\\Enemy.cs").is_err());
        assert!(check_command(r"del C:\MyGame\Assets\Prefabs\Boss.prefab").is_err());
    }

    #[test]
    fn p1_07_08_encoded_colon_equals_and_secret_wildcards_blocked() {
        // P1-07: ':' ve '=' ile bitişik -enc/-encodedcommand bypass'ları engellenmeli
        assert!(check_command("powershell -enc:SQBFAFgA").is_err());
        assert!(check_command("pwsh -ec:abc123").is_err());
        assert!(check_command("powershell -encodedcommand=SQBFAFgA").is_err());
        assert!(check_command("powershell /enc:abc").is_err());
        // P1-08: Joker karakter ve Windows 8.3 kısa adlarıyla sır dosyası erişimi engellenmeli
        assert!(check_command(r"Get-Content data\a*.json").is_err());
        assert!(check_command(r"type data\*").is_err());
        assert!(check_command(r"cat data\auth~1.jso").is_err());
        assert!(check_command(r"Get-Content data\cloud-~1.jso").is_err());
        assert!(check_command(r"Get-Content data\embed-~1.jso").is_err());
        // Güvenli normal dosya erişimi izinli olmalı
        assert!(check_command(r"Get-Content src\main.rs").is_ok());
    }

    #[test]
    fn python_regex_with_escaped_dot_paren_is_not_blocked_as_ps_dot_source() {
        let py_cmd = r#"python -c "import re; new = re.findall(r'P(\d)\.(\d{1,2})', 'P0.1'); print('P'+new[0][0])""#;
        assert!(check_command(py_cmd).is_ok(), "Masum python regex engellenmemeli");
        // Tırnak içi regex'te 'kill' geçse bile masum python grep engellenmemeli
        let grep_cmd = r#"python "C:\Users\serve\Minus\calismalar\grep.py" "not\(windows\)|is_pid_alive|kill\(pid" "C:\Users\serve\Minus\app-rust\crates\core\src\process_guard.rs" 30"#;
        assert_eq!(check_command(grep_cmd), Ok(()), "Tırnak içi kill regexi self-kill sayılmamalı");
        // Gerçek PowerShell dinamik çağrıları ve gerçek kill komutları hâlâ engellenmeli
        assert!(check_command(r"&('i'+'ex') 'whoami'").is_err());
        assert!(check_command(r"echo ok; .('i'+'ex') 'whoami'").is_err());
        assert!(check_command(r"$x='i'+'ex'; & $x").is_err());
        assert!(check_command(r"taskkill /F /IM Minus.exe").is_err());
        assert!(check_command(r"Stop-Process -Name llama-server -Force").is_err());
    }
}
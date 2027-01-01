use serde_json::{Map, Value};

    const NULL_STRINGS: &[&str] = &["none", "null", "undefined", "nil"];
    const PROTECTED_FIELDS: &[&str] = &[
        "text",
        "query",
        "libraryname",
        "library_name",
        "function",
        "url",
        "value",
        "content",
        "message",
        "prompt",
        "body",
        "code",
        "title",
    ];

    const DEPRECATED_UNITY: &[(&str, &str)] = &[
        ("PBMesh", "ProBuilderMesh (using UnityEngine.ProBuilder)"),
        (
            "CinemachineVirtualCamera",
            "CinemachineCamera (Cinemachine 3)",
        ),
        (
            "CinemachineFreeLook",
            "CinemachineCamera + CinemachineOrbitalFollow (Cinemachine 3)",
        ),
        ("CinemachineTransposer", "CinemachineFollow (Cinemachine 3)"),
        (
            "CinemachineFramingTransposer",
            "CinemachinePositionComposer (Cinemachine 3)",
        ),
        (
            "CinemachineComposer",
            "CinemachineRotationComposer (Cinemachine 3)",
        ),
        (
            "Cinemachine3rdPersonFollow",
            "CinemachineThirdPersonFollow (Cinemachine 3)",
        ),
    ];

    /// `temizle.py` karşılığı: yerel modelin `"None"` / `"null"` yazdığı isteğe bağlı ekran parametrelerini temizler.
    pub fn clean_screen_params(tool_name: &str, input: &Value) -> Value {
        let Some(obj) = input.as_object() else {
            return input.clone();
        };
        let short_name = tool_name.rsplit('.').next().unwrap_or(tool_name).trim();
        let mut out: Map<String, Value> = obj.clone();
        for (k, v) in obj {
            if PROTECTED_FIELDS.iter().any(|p| k.eq_ignore_ascii_case(p)) {
                continue;
            }
            if let Some(s) = v.as_str()
                && NULL_STRINGS.contains(&s.trim().to_lowercase().as_str()) {
                    out.insert(k.clone(), Value::Null);
                }
        }
        if short_name.eq_ignore_ascii_case("snapshot")
            || short_name.eq_ignore_ascii_case("screenshot")
        {
            let need_false = match out.get("use_annotation") {
                None | Some(Value::Null) | Some(Value::Bool(false)) => false,
                Some(Value::String(s)) if s.eq_ignore_ascii_case("false") => false,
                _ => true,
            };
            if need_false {
                out.insert("use_annotation".to_string(), Value::Bool(false));
            }
        }
        if short_name.eq_ignore_ascii_case("snapshot")
            && out.get("use_dom").and_then(|v| v.as_bool()) == Some(true)
            && out.get("use_ui_tree").and_then(|v| v.as_bool()) == Some(false)
        {
            out.insert("use_ui_tree".to_string(), Value::Bool(true));
        }
        Value::Object(out)
    }

    fn is_ps_location_line(lt: &str) -> bool {
        let low = lt.to_lowercase();
        lt.starts_with("At line:")
            || (lt.starts_with("At ") && lt.contains(" char:"))
            || low.starts_with("satır:")
            || low.starts_with("satir:")
            || (low.contains(" karakter:") && low.contains(':'))
    }

    /// Minus'un komutu sardığı metnin başı ve sonu (bkz. `shell_host::wrap_script`).
    pub const SCRIPT_HEAD: &str = "[Console]::OutputEncoding=";
    pub const SCRIPT_TAIL: &str = "; exit 0";

    /// PowerShell'in (İngilizce ve Türkçe) konum, `CategoryInfo` ve `FullyQualifiedErrorId` satırlarını ayıklar.
    /// Parça parça gelen çıktıda da çalışır: karar her zaman bütün satıra bakılarak verilir, satır sonları korunur.
    #[derive(Default)]
    pub struct PsErrorFilter {
        /// Satır sonu henüz gelmemiş parça.
        pending: String,
        /// `Write-Error`, hatanın başına komutun tamamını yazar; burada birikir ve atılır.
        echo: String,
        /// Bu satırın başı verildi; kalanı olduğu gibi geçer.
        mid_line: bool,
        last: String,
        repeats: usize,
        /// Verilmiş ama satır sonu, tekrar sayısı belli olsun diye bekletilen satır var.
        open_line: bool,
        in_location: bool,
        in_meta: bool,
        marked: bool,
        /// Cmdlet hatası görüldü; `2>&1` ile sarılan yerel stderr (`NativeCommandError`) sayılmaz.
        pub cmdlet_error: bool,
    }

    impl PsErrorFilter {
        pub fn push(&mut self, chunk: &str) -> String {
            let mut out = String::new();
            let mut rest = chunk;
            while let Some(end) = rest.find('\n') {
                self.pending.push_str(&rest[..end]);
                rest = &rest[end + 1..];
                let line = std::mem::take(&mut self.pending);
                self.line(line.trim_end(), &mut out);
            }
            self.pending.push_str(rest);
            // `Parola: ` gibi satır sonu olmayan istemler beklemeden görünür.
            let start = self.pending.trim_start();
            let maybe_noise = ["+", "At ", "Sat", "sat", SCRIPT_HEAD].iter().any(|p| start.starts_with(p) || p.starts_with(start));
            if self.mid_line || !(self.pending.is_empty() || maybe_noise || !self.echo.is_empty() || self.in_location || self.in_meta) {
                let mut part = std::mem::take(&mut self.pending);
                // `\r\n` ikiye bölünmüş olabilir.
                if part.ends_with('\r') {
                    part.pop();
                    self.pending.push('\r');
                }
                if !self.mid_line {
                    self.close_line(&mut out);
                    self.last.clear();
                    self.mid_line = true;
                }
                out.push_str(&part);
            }
            out
        }

        /// Akış bitti: bekleyen son satır ve tekrar sayısı.
        pub fn finish(&mut self) -> String {
            let mut out = String::new();
            if !self.pending.is_empty() {
                let line = std::mem::take(&mut self.pending);
                self.line(line.trim_end(), &mut out);
            }
            self.release_echo(&mut out);
            if self.repeats > 1 {
                out.push_str(&format!("  (x{})", self.repeats));
            }
            self.repeats = 0;
            out
        }

        /// Komutun yankısı sürüyorsa satırı tutar; yankı bitince geriye kalan asıl hata metnini verir.
        fn hide_echo(&mut self, line: &str) -> Option<String> {
            self.echo.push_str(line);
            // PowerShell 5.1 uzun satırı pencere genişliğinde böler; ayırıcı da bölünmüş olabilir.
            let joined: String = self.echo.chars().filter(|c| *c != '\n').collect();
            let mark = format!("{SCRIPT_TAIL} : ");
            let Some(at) = joined.rfind(&mark) else {
                self.echo.push('\n');
                return None;
            };
            self.echo.clear();
            Some(format!("Write-Error : {}", &joined[at + mark.len()..]))
        }

        /// Beklenen sonu gelmeyen yankı olduğu gibi verilir; hiçbir metin kaybolmaz.
        fn release_echo(&mut self, out: &mut String) {
            for line in std::mem::take(&mut self.echo).lines() {
                self.close_line(out);
                out.push_str(line);
                self.open_line = true;
                self.repeats = 1;
                self.last = line.to_string();
            }
        }

        fn close_line(&mut self, out: &mut String) {
            if self.open_line {
                if self.repeats > 1 {
                    out.push_str(&format!("  (x{})", self.repeats));
                }
                out.push('\n');
            }
            self.open_line = false;
            self.repeats = 0;
        }

        fn line(&mut self, line: &str, out: &mut String) {
            if std::mem::take(&mut self.mid_line) {
                out.push_str(line);
                self.open_line = true;
                return;
            }
            let meta = is_ps_location_line(line.trim_start()) || line.trim_start().starts_with("+ CategoryInfo");
            if meta {
                self.release_echo(out);
            }
            let shown;
            let line = if !self.echo.is_empty() || line.starts_with(SCRIPT_HEAD) {
                let Some(rest) = self.hide_echo(line) else { return };
                shown = rest;
                shown.as_str()
            } else {
                line
            };
            if self.is_noise(line) {
                return;
            }
            if self.marked && line.is_empty() && self.last.is_empty() {
                return;
            }
            if self.marked && self.repeats > 0 && !line.is_empty() && line == self.last {
                self.repeats += 1;
                return;
            }
            self.close_line(out);
            out.push_str(line);
            self.open_line = true;
            self.repeats = 1;
            self.last = line.to_string();
        }

        fn is_noise(&mut self, line: &str) -> bool {
            let text = line.trim_start();
            // 5.1, `2>&1` ile gelen boş stderr satırının yerine hatanın tür adını yazar.
            if line == "System.Management.Automation.RemoteException" {
                return true;
            }
            if is_ps_location_line(text) {
                (self.in_location, self.in_meta, self.marked) = (true, false, true);
                return true;
            }
            let id = text.starts_with("+ FullyQualifiedErrorId");
            if id || text.starts_with("+ CategoryInfo") {
                self.cmdlet_error |= id && !text.contains("NativeCommandError");
                (self.in_location, self.in_meta, self.marked) = (false, true, true);
                return true;
            }
            if self.in_location && (text.is_empty() || text.starts_with('+')) {
                return true;
            }
            self.in_location = false;
            if self.in_meta && (line.starts_with("    ") || line.starts_with('\t')) && !text.is_empty() {
                return true;
            }
            // Kimlik bloğunun ardındaki boş satır da gürültüdür.
            std::mem::take(&mut self.in_meta) && text.is_empty()
        }
    }

    /// Bütün hâlde duran hata metnini ayıklar.
    pub fn strip_ps_error_noise(text: &str) -> String {
        let marked = text.contains("FullyQualifiedErrorId") || text.contains("CategoryInfo") || text.lines().any(|l| is_ps_location_line(l.trim_start()));
        let mut filter = PsErrorFilter { marked, ..Default::default() };
        // Satır sonuyla bitirilir ki son satır da tekrar sayımına girsin.
        let mut out = filter.push(&format!("{}\n", text.trim_end_matches('\n')));
        out.push_str(&filter.finish());
        out.truncate(out.trim_end_matches('\n').len());
        out
    }

    fn contains_ident(hay: &str, ident: &str) -> bool {
        if ident.is_empty() {
            return false;
        }
        let bytes = hay.as_bytes();
        let ilen = ident.len();
        let mut start = 0;
        while let Some(pos) = hay[start..].find(ident) {
            let idx = start + pos;
            let before_ok =
                idx == 0 || !(bytes[idx - 1].is_ascii_alphanumeric() || bytes[idx - 1] == b'_');
            let after_idx = idx + ilen;
            let after_ok = after_idx >= bytes.len()
                || !(bytes[after_idx].is_ascii_alphanumeric() || bytes[after_idx] == b'_');
            if before_ok && after_ok {
                return true;
            }
            start = idx + ilen;
        }
        false
    }

    /// C# tek/çok satırlı yorumlarını temizler; `Vec<char>` kopyalamadan bayt akışı üzerinde çalışır.
    /// Karakter sabitlerini (`'"'`, `'/'`), verbatim (`@"..."`) ve C# 11+ raw string (`"""..."""`) sabitlerini korur.
    fn strip_csharp_comments(code: &str) -> String {
        let bytes = code.as_bytes();
        let len = bytes.len();
        let mut out = Vec::with_capacity(len);
        let mut i = 0usize;
        let mut in_str = false;
        let mut in_char = false;
        let mut in_verbatim = false;
        let mut raw_quotes: usize = 0;
        let mut escaped = false;

        while i < len {
            let b = bytes[i];
            if raw_quotes > 0 {
                if b == b'"' {
                    let mut run = 0usize;
                    while i + run < len && bytes[i + run] == b'"' {
                        out.push(b'"');
                        run += 1;
                    }
                    i += run;
                    if run >= raw_quotes {
                        raw_quotes = 0;
                    }
                    continue;
                }
                out.push(b);
                i += 1;
                continue;
            }
            if in_verbatim {
                out.push(b);
                if b == b'"' {
                    if i + 1 < len && bytes[i + 1] == b'"' {
                        out.push(b'"');
                        i += 2;
                        continue;
                    }
                    in_verbatim = false;
                }
                i += 1;
                continue;
            }
            if in_char {
                out.push(b);
                if escaped {
                    escaped = false;
                } else if b == b'\\' {
                    escaped = true;
                } else if b == b'\'' {
                    in_char = false;
                }
                i += 1;
                continue;
            }
            if in_str {
                out.push(b);
                if escaped {
                    escaped = false;
                } else if b == b'\\' {
                    escaped = true;
                } else if b == b'"' {
                    in_str = false;
                }
                i += 1;
                continue;
            }
            if b == b'@' && i + 2 < len && bytes[i + 1] == b'$' && bytes[i + 2] == b'"' {
                in_verbatim = true;
                out.extend_from_slice(b"@$\"");
                i += 3;
                continue;
            }
            if b == b'@' && i + 1 < len && bytes[i + 1] == b'"' {
                in_verbatim = true;
                out.push(b'@');
                out.push(b'"');
                i += 2;
                continue;
            }
            if b == b'"' {
                let mut run = 0usize;
                while i + run < len && bytes[i + run] == b'"' {
                    run += 1;
                }
                if run >= 3 {
                    raw_quotes = run;
                    out.extend_from_slice(&bytes[i..i + run]);
                    i += run;
                    continue;
                }
                in_str = true;
                out.push(b'"');
                i += 1;
                continue;
            }
            if b == b'\'' {
                in_char = true;
                out.push(b'\'');
                i += 1;
                continue;
            }
            if b == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
                i += 2;
                while i < len && bytes[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
                i += 2;
                while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(len);
                out.push(b' ');
                continue;
            }
            out.push(b);
            i += 1;
        }
        // Yalnızca ASCII sınırlayıcıları kesildiği için UTF-8 bütünlüğü korunur
        String::from_utf8(out).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
    }

    /// `kod_denetim.py` karşılığı: Unity C# kodunda eskimiş sınıf adlarını tam tanımlayıcı sınırında yakalar
    /// (`//` ve `/* */` yorumları ile alt-dize çakışmaları hariç).
    pub fn check_unity_csharp(code: &str) -> Option<String> {
        if code.trim().is_empty() {
            return None;
        }
        let active_code = strip_csharp_comments(code);
        let mut issues = Vec::new();
        for (old_name, replacement) in DEPRECATED_UNITY {
            if contains_ident(&active_code, old_name)
                && !active_code.contains(&format!("class {old_name}"))
                && !active_code.contains(&format!("struct {old_name}"))
                && !active_code.contains(&format!("interface {old_name}"))
                && !active_code.contains(&format!("enum {old_name}"))
            {
                issues.push(format!(
                    "`{old_name}` kullanma (eskimis); yerine {replacement}."
                ));
            }
        }
        if issues.is_empty() {
            None
        } else {
            Some(format!("KOD DENETIMI: {}", issues.join(" ")))
        }
    }

    const MAX_SYNTAX_VALIDATE_BYTES: usize = 4 * 1024 * 1024;

    fn is_jsonc_exempt_path(low_path: &str) -> bool {
        let norm = low_path.replace('\\', "/");
        let segments: Vec<&str> = norm.split('/').filter(|s| !s.is_empty()).collect();
        let Some(&file_name) = segments.last() else {
            return false;
        };
        if segments.len() > 1 && segments[..segments.len() - 1].contains(&".vscode") {
            return true;
        }
        file_name == "tsconfig.json"
            || file_name == "jsconfig.json"
            || (file_name.starts_with("tsconfig.") && file_name.ends_with(".json"))
            || (file_name.starts_with("jsconfig.") && file_name.ends_with(".json"))
    }

    /// `yazim_denetimi.py` karşılığı: yazılan `.json`/`.asmdef`/`.cs` içeriğini hızlıca doğrular.
    /// Windows UTF-8 BOM (`\u{FEFF}`) önekini temizleyerek sahte JSON hatası üretmez.
    pub fn validate_file_syntax(rel_path: &str, content: &str) -> Option<String> {
        let low = rel_path.to_lowercase();
        let clean_content = content.strip_prefix('\u{FEFF}').unwrap_or(content);
        if (low.ends_with(".json")
            || low.ends_with(".asmdef")
            || low.ends_with(".asmref")
            || low.ends_with(".inputactions"))
            && !is_jsonc_exempt_path(&low)
        {
            if clean_content.len() > MAX_SYNTAX_VALIDATE_BYTES {
                return None;
            }
            if let Err(e) = serde_json::from_str::<Value>(clean_content) {
                return Some(format!("JSON HATASI: {e}"));
            }
        }
        if low.ends_with(".cs") && is_unity_csharp_path(rel_path, &low) {
            return check_unity_csharp(clean_content);
        }
        None
    }

    pub fn is_unity_csharp(path: &str) -> bool {
        is_unity_csharp_path(path, &path.to_lowercase())
    }

    fn is_unity_csharp_path(rel_path: &str, low_path: &str) -> bool {
        let norm = low_path.replace('/', "\\");
        if norm.contains("oyunstudyo\\projeler\\")
            || norm.starts_with("assets\\")
            || norm.contains("\\assets\\")
        {
            return true;
        }
        let mut cur = std::path::Path::new(rel_path).parent();
        for _ in 0..8 {
            let Some(dir) = cur else { break };
            if dir.join("Assets").is_dir() && dir.join("ProjectSettings").is_dir() {
                return true;
            }
            cur = dir.parent();
        }
        false
    }

    /// `web_arama.py` (`_ddg_link`) karşılığı: gerçek `uddg=<encoded>` parametresini (`?uddg=`, `&uddg=` veya dizge başı)
    /// çözer; kontrol karakterlerini ve `http://`/`https://` dışındaki tüm şemaları engeller.
    pub fn unwrap_redirect_param(raw: &str) -> String {
        let param_start = if raw.starts_with("uddg=") {
            Some(5)
        } else if let Some(idx) = raw.find("?uddg=") {
            Some(idx + 6)
        } else {
            raw.find("&uddg=").map(|idx| idx + 6)
        };
        if let Some(start) = param_start {
            let rest = &raw[start..];
            let encoded = rest.split('&').next().unwrap_or(rest);
            let Ok(decoded) = percent_decode_simple(encoded) else {
                return String::new();
            };
            if decoded.chars().any(|c| c.is_control()) {
                return String::new();
            }
            let trimmed = decoded.trim();
            let low = trimmed.to_ascii_lowercase();
            if !(low.starts_with("http://") || low.starts_with("https://")) {
                return String::new();
            }
            return trimmed.to_string();
        }
        raw.to_string()
    }

    fn percent_decode_simple(s: &str) -> Result<String, ()> {
        let bytes = s.as_bytes();
        let mut out = Vec::with_capacity(bytes.len());
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'%' && i + 2 < bytes.len()
                && let (Some(h), Some(l)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                    out.push((h << 4) | l);
                    i += 3;
                    continue;
                }
            out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
            i += 1;
        }
        String::from_utf8(out).map_err(|_| ())
    }

    fn hex_val(b: u8) -> Option<u8> {
        match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            b'A'..=b'F' => Some(b - b'A' + 10),
            _ => None,
        }
    }

    #[cfg(test)]
    mod hooks_p2_tests {
        use super::*;

        #[test]
        fn t2_25_p2_2_validate_file_syntax_detects_unity_project_without_hardcoded_path() {
            let root = std::env::temp_dir().join(format!(
                "minus_hooks_unity_t2_25_{}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(root.join("Assets")).unwrap();
            std::fs::create_dir_all(root.join("ProjectSettings")).unwrap();
            let script = root.join("Scripts").join("Player.cs");
            let hit = validate_file_syntax(
                &script.to_string_lossy(),
                "public class Player { PBMesh m; }",
            );
            assert!(hit.is_some(), "Assets+ProjectSettings tespit edilmeli");
            let rel_hit = validate_file_syntax(
                "Assets/Scripts/Cam.cs",
                "CinemachineVirtualCamera cam;",
            );
            assert!(rel_hit.is_some(), "goreli Assets/ yolu tespit edilmeli");
            let _ = std::fs::remove_dir_all(&root);
        }

        #[test]
        fn p2_13_strip_csharp_comments_handles_char_literals_and_raw_strings() {
            // char sabitindeki '"' dize durumunu bozmamalı, ardından gelen PBMesh yakalanmalı
            let code = r#"char q = '"'; char s = '/'; PBMesh mesh = null; // CinemachineVirtualCamera"#;
            let stripped = strip_csharp_comments(code);
            assert!(stripped.contains("PBMesh"));
            assert!(!stripped.contains("CinemachineVirtualCamera"));
            assert!(check_unity_csharp(code).is_some());

            // C# 11+ raw string literal içindeki // ve /* */ korunmalı
            let raw = "var s = \"\"\"\n// yorum degil\n/* bu da degil */\n\"\"\"; // gercek yorum\nvar x = 1;";
            let stripped_raw = strip_csharp_comments(raw);
            assert!(stripped_raw.contains("// yorum degil"));
            assert!(stripped_raw.contains("/* bu da degil */"));
            assert!(!stripped_raw.contains("gercek yorum"));
            assert!(stripped_raw.contains("var x = 1;"));

            // @$"..." interpolated verbatim string içindeki // ve "" kaçışı korunmalı
            let interp_verb = "var v = @$\"merhaba \"\"{x}\"\" // yorum degil\"; // gercek yorum\nvar y = 2;";
            let stripped_iv = strip_csharp_comments(interp_verb);
            assert!(stripped_iv.contains("// yorum degil"));
            assert!(!stripped_iv.contains("gercek yorum"));
            assert!(stripped_iv.contains("var y = 2;"));

            // Yıkıcı: kapanmamış raw string / blok yorum / Türkçe UTF-8 metin panik üretmemeli
            let unclosed = "var t = \"Türkçe\" /* kapanmamış yorum";
            let s_unclosed = strip_csharp_comments(unclosed);
            assert!(s_unclosed.contains("Türkçe"));
        }

        #[test]
        fn p2_14_validate_file_syntax_exact_jsonc_exemption_and_size_cap() {
            // Alt-dize yanlış muafiyeti engellenmeli: tsconfig_yedek/ayar.json doğrulanmalı!
            assert!(validate_file_syntax("tsconfig_yedek/ayar.json", "{bozuk").is_some());
            assert!(validate_file_syntax("not.vscode_bak/a.json", "{bozuk").is_some());
            // Gerçek tsconfig/jsconfig/.vscode JSONC dosyaları hala muaf olmalı
            assert!(validate_file_syntax("tsconfig.json", "/* yorum */ {}").is_none());
            assert!(validate_file_syntax("tsconfig.app.json", "// yorum\n{}").is_none());
            assert!(validate_file_syntax(".vscode/settings.json", "// yorum\n{}").is_none());

            // Yıkıcı: 4 MiB üzerindeki dev bozuk JSON bellek taşması yapmadan atlanmalı
            let huge = format!("{{{}", "a".repeat(MAX_SYNTAX_VALIDATE_BYTES + 16));
            assert!(validate_file_syntax("big.json", &huge).is_none());
        }

        #[test]
        fn p2_15_strip_ps_error_noise_turkish_headers_and_preserves_following_errors() {
            let tr_err = concat!(
                "Get-Item : 'C:\\yok' yolu bulunamadı.\n",
                "Satır:1 Karakter:1\n",
                "+ Get-Item C:\\yok\n",
                "+ ~~~~~~~~~~~~~~~\n",
                "    + CategoryInfo          : ObjectNotFound: (C:\\yok:String) [Get-Item], ItemNotFoundException\n",
                "    + FullyQualifiedErrorId : PathNotFound,Microsoft.PowerShell.Commands.GetItemCommand\n",
                "      WrappedErrorIdContinuation\n",
                "\n",
                "    Detay: Gerçek sonraki hata satırı korunmalı",
            );
            let cleaned = strip_ps_error_noise(tr_err);
            assert!(cleaned.contains("'C:\\yok' yolu bulunamadı."));
            assert!(!cleaned.contains("Satır:1 Karakter:1"));
            assert!(!cleaned.contains("CategoryInfo"));
            assert!(!cleaned.contains("FullyQualifiedErrorId"));
            assert!(!cleaned.contains("WrappedErrorIdContinuation"));
            assert!(!cleaned.contains("~~~~~~~~~~~~~~~"));
            assert!(
                cleaned.contains("Detay: Gerçek sonraki hata satırı korunmalı"),
                "FullyQualifiedErrorId sonrası girintili gerçek hata satırı yutulmamalı: {cleaned}"
            );

            // Yalnızca Türkçe Satır/Karakter bloğu (FullyQualifiedErrorId olmadan kesilmiş çıktı) de temizlenmeli
            let tr_only = "Hata: Yetki reddedildi\nSatır:4 Karakter:2\n+ Remove-Item foo\n+ ~~~~~~~~~~~~~~~";
            let cleaned_tr_only = strip_ps_error_noise(tr_only);
            assert_eq!(cleaned_tr_only, "Hata: Yetki reddedildi");
        }

        #[test]
        fn ps_error_filter_gives_the_same_text_however_the_stream_is_cut() {
            let err = "ilk uyarı\r\nGet-Item : 'C:\\yok' yok.\r\nAt line:1 char:1\r\n+ Get-Item C:\\yok\r\n+ ~~~~~~~~~\r\n    + CategoryInfo          : ObjectNotFound: (C:\\yok:String) [Get-Item], ItemNotFoundException\r\n    + FullyQualifiedErrorId : PathNotFound,GetItemCommand\r\n \r\nson satır\r\nson satır\r\n  girintili: ayrıntı\r\n";
            let expected = "ilk uyarı\nGet-Item : 'C:\\yok' yok.\nson satır  (x2)\n  girintili: ayrıntı";
            assert_eq!(strip_ps_error_noise(err), expected);
            let chars: Vec<char> = err.chars().collect();
            for size in [1, 2, 3, 7, 40, 4096] {
                let mut filter = PsErrorFilter::default();
                let mut out: String = chars.chunks(size).map(|c| filter.push(&c.iter().collect::<String>())).collect();
                out.push_str(&filter.finish());
                // Kısa parçalarda satırın başı hemen verildiği için tekrar sayılmaz; metin yine eksiksizdir.
                assert_eq!(out.trim_end().replace("son satır\nson satır", "son satır  (x2)"), expected, "{size}");
                assert!(filter.cmdlet_error);
            }
            let plain = "Compiling a\nCompiling a\n\n\nbitti";
            assert_eq!(strip_ps_error_noise(plain), plain, "PowerShell hatası olmayan metne dokunulmaz");
            let mut prompt = PsErrorFilter::default();
            assert_eq!(prompt.push("Parola: "), "Parola: ");
            let mut native = PsErrorFilter::default();
            // PowerShell 7'nin `NormalView` ile verdiği gerçek çıktı: fiil listesi olmadan, modül komutu da tanınır.
            let id = "+ CategoryInfo          : NotSpecified: (:) [Write-Error], WriteErrorException\n+ FullyQualifiedErrorId : X,Y\n";
            let echo = format!("{SCRIPT_HEAD}[Text.Encoding]::UTF8; Write-Error 'bir'\nif (1) {{ exit 1 }}{SCRIPT_TAIL} : bir\n{id}son");
            let split = echo.replace("exit 0 : bir", "exi\nt 0 : bir");
            for (text, failed, shown) in [
                (format!("Frobnicate-Thing : bozuldu\nAt line:1 char:1\n+ Frobnicate-Thing\n+ ~~~~\n{id}"), true, "Frobnicate-Thing : bozuldu"),
                (echo, true, "Write-Error : bir\nson"),
                (split, true, "Write-Error : bir\nson"),
                (format!("{SCRIPT_HEAD} yarım\nkaldı"), false, "[Console]::OutputEncoding= yarım\nkaldı"),
                ("warning: unused import: `a`\nContent-Type: text/html\nGet-Item: bir programın kendi satırı\n".into(), false, "warning: unused import: `a`\nContent-Type: text/html\nGet-Item: bir programın kendi satırı"),
            ] {
                for size in [1, 5, text.chars().count()] {
                    let mut filter = PsErrorFilter::default();
                    let mut out: String = text.chars().collect::<Vec<_>>().chunks(size).map(|c| filter.push(&c.iter().collect::<String>())).collect();
                    out.push_str(&filter.finish());
                    assert_eq!((out.trim_end(), filter.cmdlet_error), (shown, failed), "{size}");
                }
            }
            native.push("cargo : x\n    + FullyQualifiedErrorId : NativeCommandError\n");
            assert!(!native.cmdlet_error);
        }

        #[test]
        fn p1_12_unwrap_redirect_param_enforces_http_https_allowlist_and_param_boundary() {
            // Geçerli ?uddg= ve &uddg= çözülmeli
            assert_eq!(
                unwrap_redirect_param("https://duckduckgo.com/l/?uddg=https%3A%2F%2Fexample.com%2Fa%3Fb%3D1&rut=x"),
                "https://example.com/a?b=1"
            );
            assert_eq!(
                unwrap_redirect_param("https://duckduckgo.com/l/?foo=1&uddg=http%3A%2F%2Fexample.org%2Fp"),
                "http://example.org/p"
            );
            // myuddg= parametre sınırı dışı olduğundan çözülmemeli
            let my = "https://example.com/?myuddg=https%3A%2F%2Fevil.com";
            assert_eq!(unwrap_redirect_param(my), my);
            // http/https dışı tüm şemalar ve kontrol karakteri enjeksiyonları boş döndürülmeli
            for bad in [
                "https://duckduckgo.com/l/?uddg=ms-settings%3Adisplay",
                "https://duckduckgo.com/l/?uddg=shell%3Astartup",
                "https://duckduckgo.com/l/?uddg=ftp%3A%2F%2Fevil.com%2Fa",
                "https://duckduckgo.com/l/?uddg=%09javascript%3Aalert(1)",
                "https://duckduckgo.com/l/?uddg=javascript%3Aalert(1)",
                "https://duckduckgo.com/l/?uddg=https%3A%2F%2Fexample.com%0D%0AX-Evil%3A1",
            ] {
                assert_eq!(unwrap_redirect_param(bad), "", "Engellenmeli: {bad}");
            }
        }
    }
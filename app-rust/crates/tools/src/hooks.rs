use serde_json::{Map, Value};

    const NULL_STRINGS: &[&str] = &["none", "null", "undefined", "nil"];
    const PROTECTED_FIELDS: &[&str] = &["text", "query", "libraryName", "function", "url", "value"];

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
        let short_name = tool_name.rsplit('.').next().unwrap_or(tool_name);
        let mut out: Map<String, Value> = obj.clone();
        for (k, v) in obj {
            if PROTECTED_FIELDS.contains(&k.as_str()) {
                continue;
            }
            if let Some(s) = v.as_str() {
                if NULL_STRINGS.contains(&s.trim().to_lowercase().as_str()) {
                    out.insert(k.clone(), Value::Null);
                }
            }
        }
        if matches!(short_name, "Snapshot" | "Screenshot") {
            let need_false = match out.get("use_annotation") {
                None | Some(Value::Null) | Some(Value::Bool(false)) => false,
                Some(Value::String(s)) if s.eq_ignore_ascii_case("false") => false,
                _ => true,
            };
            if need_false {
                out.insert("use_annotation".to_string(), Value::Bool(false));
            }
        }
        if short_name == "Snapshot"
            && out.get("use_dom").and_then(|v| v.as_bool()) == Some(true)
            && out.get("use_ui_tree").and_then(|v| v.as_bool()) == Some(false)
        {
            out.insert("use_ui_tree".to_string(), Value::Bool(true));
        }
        Value::Object(out)
    }

    /// `kabuk_denetim.py` (`gurultu_ayikla`) karşılığı: PowerShell konum/CategoryInfo/FullyQualifiedErrorId gürültüsünü atar.
    pub fn strip_ps_error_noise(text: &str) -> String {
        let trimmed_lines: Vec<String> = text.lines().map(|l| l.trim_end().to_string()).collect();
        let joined = trimmed_lines.join("\n");
        if !joined.contains("FullyQualifiedErrorId") {
            return joined;
        }
        let mut out: Vec<(String, usize)> = Vec::new();
        let mut in_noise = false;
        for line in trimmed_lines {
            let lt = line.trim_start();
            let is_loc =
                lt.starts_with("At line:") || (lt.starts_with("At ") && lt.contains(" char:"));
            let is_field = lt.starts_with("+ CategoryInfo")
                || lt.starts_with("+ FullyQualifiedErrorId");
            if is_loc || is_field {
                in_noise = true;
                continue;
            }
            if in_noise
                && (line.starts_with(' ') || line.starts_with('+') || line.trim().is_empty())
            {
                continue;
            }
            in_noise = false;
            if let Some(last) = out.last_mut() {
                if last.0 == line {
                    last.1 += 1;
                    continue;
                }
            }
            out.push((line, 1));
        }
        out.into_iter()
            .map(|(s, n)| if n == 1 { s } else { format!("{s}  (x{n})") })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// `kod_denetim.py` karşılığı: Unity C# kodunda eskimiş sınıf adlarını yakalar.
    pub fn check_unity_csharp(code: &str) -> Option<String> {
        if code.trim().is_empty() {
            return None;
        }
        let mut issues = Vec::new();
        for (old_name, replacement) in DEPRECATED_UNITY {
            if code.contains(old_name)
                && !code.contains(&format!("class {old_name}"))
                && !code.contains(&format!("struct {old_name}"))
                && !code.contains(&format!("interface {old_name}"))
                && !code.contains(&format!("enum {old_name}"))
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

    /// `yazim_denetimi.py` karşılığı: yazılan `.json`/`.asmdef`/`.cs` içeriğini hızlıca doğrular.
    pub fn validate_file_syntax(rel_path: &str, content: &str) -> Option<String> {
        let low = rel_path.to_lowercase();
        if (low.ends_with(".json")
            || low.ends_with(".asmdef")
            || low.ends_with(".asmref")
            || low.ends_with(".inputactions"))
            && !low.contains("tsconfig")
            && !low.contains("jsconfig")
            && !low.contains(".vscode")
        {
            if let Err(e) = serde_json::from_str::<Value>(content) {
                return Some(format!("JSON HATASI: {e}"));
            }
        }
        if low.ends_with(".cs") && low.replace('/', "\\").contains("oyunstudyo\\projeler\\") {
            return check_unity_csharp(content);
        }
        None
    }

    /// `web_arama.py` (`_ddg_link`) karşılığı: `uddg=<encoded>` parametresini çözer.
    pub fn unwrap_redirect_param(raw: &str) -> String {
        if let Some(idx) = raw.find("uddg=") {
            let rest = &raw[idx + 5..];
            let encoded = rest.split('&').next().unwrap_or(rest);
            if let Ok(decoded) = percent_decode_simple(encoded) {
                return decoded;
            }
        }
        raw.to_string()
    }

    fn percent_decode_simple(s: &str) -> Result<String, ()> {
        let bytes = s.as_bytes();
        let mut out = Vec::with_capacity(bytes.len());
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'%' && i + 2 < bytes.len() {
                if let (Some(h), Some(l)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                    out.push((h << 4) | l);
                    i += 3;
                    continue;
                }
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
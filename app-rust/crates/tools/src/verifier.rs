//! Deterministic Task Verification Gate (Evaluator-Optimizer Doğrulama Kapısı).
//!
//! Tur boyunca değiştirilen/yazılan dosyalar üzerinde 0 LLM çağrısı ve 0 ek VRAM ile
//! deterministik disk varlığı, boş olmama ve uzantıya göre hızlı sözdizimi doğrulaması yapar.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const MAX_VERIFY_FILE_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct VerificationItem {
    pub path: String,
    pub ok: bool,
    pub check: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct VerificationReport {
    pub passed: bool,
    pub checked: usize,
    pub failed: usize,
    pub items: Vec<VerificationItem>,
}

impl VerificationReport {
    pub fn empty() -> Self {
        Self {
            passed: true,
            checked: 0,
            failed: 0,
            items: Vec::new(),
        }
    }

    /// Başarısız doğrulamaları modele geri beslenecek yapılandırılmış blok olarak biçimlendirir.
    pub fn format_failure_feedback(&self, attempt: u32, max_attempts: u32) -> String {
        let mut lines = vec![format!(
            "[DOĞRULAMA BAŞARISIZ — Deneme {attempt}/{max_attempts}]"
        )];
        lines.push(
            "Aşağıdaki değiştirilen dosya(lar) deterministik doğrulamadan geçemedi. Lütfen hataları düzeltip tekrar doğrula:"
                .to_string(),
        );
        for it in &self.items {
            if !it.ok {
                lines.push(format!("- `{}` [{}]: {}", it.path, it.check, it.message));
            }
        }
        lines.join("\n")
    }
}

/// CSS'te süslü parantez (`{ }`) dengesini string ve yorumları atlayarak kontrol eder. CSS'te `//` yorum değildir;
/// `url(https://…)` içinde geçer.
fn check_balanced_braces(content: &str) -> Option<String> {
    let mut brace_depth: i64 = 0;
    let bytes = content.as_bytes();
    let mut i = 0;
    let mut in_single = false;
    let mut in_double = false;
    let mut in_block_comment = false;

    while i < bytes.len() {
        let b = bytes[i];
        let next = bytes.get(i + 1).copied();

        if in_block_comment {
            if b == b'*' && next == Some(b'/') {
                in_block_comment = false;
                i += 2;
                continue;
            }
            i += 1;
            continue;
        }
        if in_single {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == b'\'' || b == b'\n' {
                in_single = false;
            }
            i += 1;
            continue;
        }
        if in_double {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == b'"' {
                in_double = false;
            }
            i += 1;
            continue;
        }

        if b == b'/' && next == Some(b'*') {
            in_block_comment = true;
            i += 2;
            continue;
        }
        match b {
            b'\'' => in_single = true,
            b'"' => in_double = true,
            b'{' => brace_depth += 1,
            b'}' => {
                brace_depth -= 1;
                if brace_depth < 0 {
                    return Some("Fazla kapanan '}' parantezi tespit edildi.".to_string());
                }
            }
            _ => {}
        }
        i += 1;
    }

    if brace_depth != 0 {
        return Some(format!(
            "Dengesiz '{{'/'}}' bloğu ({brace_depth} açık blok kapatılmamış)."
        ));
    }
    None
}

fn check_basic_yaml(content: &str) -> Option<String> {
    let mut block_indent: Option<usize> = None;
    for (idx, line) in content.lines().enumerate() {
        let leading: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let t = line.trim();
        if let Some(bi) = block_indent {
            if t.is_empty() || leading.len() > bi {
                continue;
            }
            block_indent = None;
        }
        if leading.contains('\t') {
            return Some(format!(
                "Satır {}: YAML girintilemesinde sekme (tab) kullanılamaz.",
                idx + 1
            ));
        }
        if t.is_empty() || t.starts_with('#') || t.starts_with("---") || t == "..." || t.starts_with('-') {
            continue;
        }
        if let Some((_, val)) = t.split_once(':') {
            let v = val.trim();
            if matches!(v, "|" | ">" | "|-" | ">-" | "|+" | ">+") {
                block_indent = Some(leading.len());
            }
        }
    }
    None
}

fn check_basic_toml(content: &str) -> Option<String> {
    for (idx, raw_line) in content.lines().enumerate() {
        let t = raw_line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        // `["a",` başlık değil, satırlara bölünmüş dizinin parçasıdır.
        if t.len() > 1 && t.starts_with('[') && !t.contains([']', ',']) {
            return Some(format!(
                "Satır {}: kapatılmamış TOML bölüm başlığı ('[').",
                idx + 1
            ));
        }
    }
    None
}

fn check_node_js_syntax(path: &Path) -> Option<String> {
    let mut cmd = Command::new("node");
    cmd.arg("--check")
        .arg(path)
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let Ok(mut child) = cmd.spawn() else {
        return None;
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match child.try_wait() {
            Ok(Some(st)) => {
                if st.success() {
                    return None;
                }
                let mut err_buf = Vec::new();
                if let Some(mut se) = child.stderr.take() {
                    let _ = std::io::Read::read_to_end(&mut se, &mut err_buf);
                }
                let msg = String::from_utf8_lossy(&err_buf).trim().to_string();
                let first = msg
                    .lines()
                    .find(|l| l.contains("SyntaxError") || l.contains("Error"))
                    .or_else(|| msg.lines().last())
                    .unwrap_or("JavaScript sözdizimi hatası")
                    .trim();
                return Some(first.chars().take(240).collect());
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    minus_core::kill_process_tree(&mut child);
                    return None;
                }
                std::thread::sleep(Duration::from_millis(30));
            }
            Err(_) => return None,
        }
    }
}

fn check_python_syntax(path: &Path) -> Option<String> {
    let mut cmd = Command::new("python");
    // `py_compile` kullanıcının klasörüne `__pycache__` bırakırdı.
    cmd.args(["-c", "import sys; compile(open(sys.argv[1], 'rb').read(), sys.argv[1], 'exec')"])
        .arg(path)
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let Ok(mut child) = cmd.spawn() else {
        // Sistemde `python` yoksa sahte hata üretme
        return None;
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match child.try_wait() {
            Ok(Some(st)) => {
                if st.success() {
                    return None;
                }
                let mut err_buf = Vec::new();
                if let Some(mut se) = child.stderr.take() {
                    let _ = std::io::Read::read_to_end(&mut se, &mut err_buf);
                }
                let msg = String::from_utf8_lossy(&err_buf).trim().to_string();
                // Python kurulu değilse Windows'un yönlendiricisi de hata koduyla döner; o bir sözdizimi hatası değildir.
                return msg.lines().last().filter(|l| l.contains("Error: ")).map(|l| l.trim().chars().take(240).collect());
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    minus_core::kill_process_tree(&mut child);
                    return None;
                }
                std::thread::sleep(Duration::from_millis(30));
            }
            Err(_) => return None,
        }
    }
}

fn verify_single_file(path: &Path) -> VerificationItem {
    let display = path.to_string_lossy().to_string();
    let meta = match fs::metadata(path) {
        Ok(m) => m,
        Err(_) => {
            return VerificationItem {
                path: display,
                ok: false,
                check: "exists".to_string(),
                message: "Dosya diskte bulunamadı.".to_string(),
            };
        }
    };
    if !meta.is_file() {
        return VerificationItem {
            path: display,
            ok: false,
            check: "file".to_string(),
            message: "Yol normal bir dosya değil.".to_string(),
        };
    }
    let name = path.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let empty_by_design = matches!(name.as_str(), "__init__.py" | "py.typed" | ".nojekyll") || name.ends_with("keep") || name.ends_with("ignore");
    if meta.len() == 0 && !empty_by_design {
        return VerificationItem {
            path: display,
            ok: false,
            check: "non_empty".to_string(),
            message: "Dosya boş (0 bayt).".to_string(),
        };
    }
    if meta.len() > MAX_VERIFY_FILE_BYTES {
        return VerificationItem {
            path: display,
            ok: true,
            check: "size_ok".to_string(),
            message: "Disk varlığı doğrulandı (büyük dosya).".to_string(),
        };
    }

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    if ext == "py" {
        if let Some(err) = check_python_syntax(path) {
            return VerificationItem {
                path: display,
                ok: false,
                check: "py_compile".to_string(),
                message: err,
            };
        }
        return VerificationItem {
            path: display,
            ok: true,
            check: "py_compile".to_string(),
            message: "Python sözdizimi doğrulandı.".to_string(),
        };
    }

    let Ok(raw_text) = fs::read_to_string(path) else {
        // İkili dosya (ör. png/wav/glb): varlık + boyut > 0 yeterli
        return VerificationItem {
            path: display,
            ok: true,
            check: "binary_ok".to_string(),
            message: format!("Dosya doğrulandı ({} bayt).", meta.len()),
        };
    };
    let clean = raw_text.strip_prefix('\u{FEFF}').unwrap_or(&raw_text);

    // 1) Mevcut hooks sözdizimi doğrulayıcısı (.json/.asmdef/.cs)
    if let Some(err) = crate::hooks::validate_file_syntax(&display, clean) {
        return VerificationItem {
            path: display,
            ok: false,
            check: "syntax".to_string(),
            message: err,
        };
    }

    // 2) Ek uzantı doğrulamaları
    match ext.as_str() {
        "yaml" | "yml" => {
            if let Some(err) = check_basic_yaml(clean) {
                return VerificationItem {
                    path: display,
                    ok: false,
                    check: "yaml_syntax".to_string(),
                    message: err,
                };
            }
        }
        "toml" => {
            if let Some(err) = check_basic_toml(clean) {
                return VerificationItem {
                    path: display,
                    ok: false,
                    check: "toml_syntax".to_string(),
                    message: err,
                };
            }
        }
        "js" | "mjs" | "cjs" => {
            if let Some(err) = check_node_js_syntax(path) {
                return VerificationItem {
                    path: display,
                    ok: false,
                    check: "node_check".to_string(),
                    message: err,
                };
            }
        }
        "css" => {
            if let Some(err) = check_balanced_braces(clean) {
                return VerificationItem {
                    path: display,
                    ok: false,
                    check: "brace_balance".to_string(),
                    message: err,
                };
            }
        }
        _ => {}
    }

    VerificationItem {
        path: display,
        ok: true,
        check: "verified".to_string(),
        message: "Doğrulandı.".to_string(),
    }
}

/// Tur boyunca dokunulan dosya yollarını tekilleştirip deterministik doğrulamadan geçirir.
pub fn verify_turn_artifacts(paths: &[PathBuf]) -> VerificationReport {
    let mut seen: HashSet<String> = HashSet::new();
    let mut items: Vec<VerificationItem> = Vec::new();
    for p in paths {
        let key = p.to_string_lossy().to_ascii_lowercase();
        if key.trim().is_empty() || !seen.insert(key) {
            continue;
        }
        items.push(verify_single_file(p));
    }
    let checked = items.len();
    let failed = items.iter().filter(|i| !i.ok).count();
    VerificationReport {
        passed: failed == 0,
        checked,
        failed,
        items,
    }
}

/// Araç çağrılarından yazma/düzenleme yapılan hedef dosya yollarını çıkarır.
pub fn extract_mutated_paths_from_tool_calls(calls: &[Value], workspace_root: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for c in calls {
        let name = c
            .pointer("/function/name")
            .or_else(|| c.get("name"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if !matches!(
            name.as_str(),
            "write_file" | "edit_file" | "patch_file"
        ) {
            continue;
        }
        let args_val = c
            .pointer("/function/arguments")
            .or_else(|| c.get("arguments"));
        let parsed: Option<Value> = match args_val {
            Some(Value::String(s)) => serde_json::from_str::<Value>(s).ok(),
            Some(Value::Object(_)) => args_val.cloned(),
            _ => None,
        };
        let Some(obj) = parsed.as_ref().and_then(|v| v.as_object()) else {
            continue;
        };
        let raw_p = obj
            .get("path")
            .or_else(|| obj.get("file_path"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        if raw_p.is_empty() {
            continue;
        }
        let pb = PathBuf::from(raw_p);
        let resolved = if pb.is_absolute() {
            pb
        } else {
            workspace_root.join(pb)
        };
        out.push(resolved);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verifier_detects_missing_empty_broken_json_js_and_passes_valid() {
        let dir = std::env::temp_dir().join(format!(
            "minus_verifier_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let missing = dir.join("missing.json");
        let empty = dir.join("empty.txt");
        fs::write(&empty, b"").unwrap();
        let bad_json = dir.join("bad.json");
        fs::write(&bad_json, r#"{"a": 1,}"#).unwrap();
        let bad_js = dir.join("bad.js");
        fs::write(&bad_js, "function f() { return 1; ").unwrap();
        let ok_json = dir.join("ok.json");
        fs::write(&ok_json, r#"{"ok": true}"#).unwrap();
        let ok_js = dir.join("ok.js");
        fs::write(&ok_js, "function f() { const r = /\\{/g; const s = \"}\"; return { a: r.test(s) }; }").unwrap();

        let rep = verify_turn_artifacts(&[
            missing.clone(),
            empty.clone(),
            bad_json.clone(),
            bad_js.clone(),
            ok_json.clone(),
            ok_js.clone(),
            ok_json.clone(), // duplicate should be deduplicated
        ]);
        assert!(!rep.passed);
        assert_eq!(rep.checked, 6);
        assert_eq!(rep.failed, 4);
        let fb = rep.format_failure_feedback(1, 2);
        assert!(fb.contains("[DOĞRULAMA BAŞARISIZ — Deneme 1/2]"));
        assert!(fb.contains("bad.json"));
        assert!(fb.contains("bad.js"));

        let ok_rep = verify_turn_artifacts(&[ok_json, ok_js]);
        assert!(ok_rep.passed);
        assert_eq!(ok_rep.checked, 2);
        assert_eq!(ok_rep.failed, 0);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn verifier_extracts_mutated_paths_from_tool_calls() {
        let root = PathBuf::from(r"C:\work");
        let calls = vec![
            serde_json::json!({"function": {"name": "read_file", "arguments": "{\"path\":\"a.rs\"}"}}),
            serde_json::json!({"function": {"name": "write_file", "arguments": "{\"path\":\"src/app.json\"}"}}),
            serde_json::json!({"function": {"name": "edit_file", "arguments": {"path": "ui/main.jsx"}}}),
        ];
        let paths = extract_mutated_paths_from_tool_calls(&calls, &root);
        assert_eq!(paths.len(), 2);
        assert_eq!(paths[0], root.join("src/app.json"));
        assert_eq!(paths[1], root.join("ui/main.jsx"));
    }

    #[test]
    fn valid_files_are_not_reported_as_broken() {
        let dir = std::env::temp_dir().join(format!("minus_verifier_gecerli_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join(".vscode")).unwrap();
        for (name, text) in [
            ("__init__.py", ""),
            (".gitkeep", ""),
            ("tsconfig.json", "{\n  // yorum\n  \"strict\": true,\n}"),
            (".vscode/settings.json", "{ /* yorum */ \"a\": 1 }"),
            ("stil.css", "a { background: url(https://x.test/a.png); }\nb { color: red }"),
            ("ayar.toml", "x = [\n  [\"a\",\n   \"b\"],\n]\n"),
        ] {
            let file = dir.join(name);
            fs::write(&file, text).unwrap();
            let item = verify_single_file(&file);
            assert!(item.ok, "{name}: {}", item.message);
        }
        for (name, text) in [("b.css", "a { color: red"), ("b.toml", "[bolum\nx = 1"), ("b.json", "{,}"), ("b.py", "")] {
            fs::write(dir.join(name), text).unwrap();
            assert!(!verify_single_file(&dir.join(name)).ok, "{name}");
        }
        let _ = fs::remove_dir_all(&dir);
    }
}

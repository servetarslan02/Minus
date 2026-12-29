use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs,
    path::Path,
    process::Command,
};

const SKIP_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "dist",
    "ui-dist",
    ".next",
    "__pycache__",
    "yedekler",
    "logs",
    ".venv",
    "venv",
];

/// `.gitignore` kurallarını yükler (dizin, dosya adı, `*.uzantı`, `**/` ve göreli yol kalıpları).
fn load_gitignore_rules(root: &Path) -> Vec<String> {
    let Ok(raw) = fs::read_to_string(root.join(".gitignore")) else {
        return Vec::new();
    };
    raw.lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with('!'))
        .map(|l| {
            let mut s = l.replace('\\', "/");
            while let Some(rest) = s.strip_prefix("**/") {
                s = rest.to_string();
            }
            s.trim_start_matches('/').trim_end_matches('/').to_string()
        })
        .filter(|l| !l.is_empty())
        .collect()
}

fn matches_gitignore(name: &str, rel_path: &str, rules: &[String]) -> bool {
    for rule in rules {
        if let Some(suffix) = rule.strip_prefix('*') {
            if !suffix.contains('/') && name.ends_with(suffix) {
                return true;
            }
        } else if let Some((dir_part, pat_part)) = rule.split_once("/*") {
            if let Some(parent) = rel_path.rsplit_once('/').map(|(p, _)| p) {
                if parent == dir_part && name.ends_with(pat_part) {
                    return true;
                }
            }
        } else if rule.contains('/') {
            if rel_path == rule || rel_path.starts_with(&format!("{rule}/")) {
                return true;
            }
        } else if name.eq_ignore_ascii_case(rule) {
            return true;
        }
    }
    false
}

fn walk_project_stats(
    root: &Path,
    dir: &Path,
    depth: usize,
    rules: &[String],
    ext_counts: &mut BTreeMap<String, usize>,
    top_dirs: &mut Vec<String>,
    manifests: &mut Vec<String>,
    total_files: &mut usize,
    skipped_gitignore: &mut usize,
) {
    if depth > 6 || *total_files >= 4000 {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for ent in rd.flatten() {
        let name = ent.file_name().to_string_lossy().to_string();
        if name.starts_with('.') && name != ".github" {
            continue;
        }
        let path = ent.path();
        let rel = path
            .strip_prefix(root)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| name.clone());
        if matches_gitignore(&name, &rel, rules) {
            *skipped_gitignore += 1;
            continue;
        }
        if path.is_dir() {
            if SKIP_DIRS.iter().any(|s| s.eq_ignore_ascii_case(&name)) {
                continue;
            }
            if depth == 0 {
                top_dirs.push(name);
            }
            walk_project_stats(
                root,
                &path,
                depth + 1,
                rules,
                ext_counts,
                top_dirs,
                manifests,
                total_files,
                skipped_gitignore,
            );
        } else if path.is_file() {
            *total_files += 1;
            let low = name.to_ascii_lowercase();
            if matches!(
                low.as_str(),
                "cargo.toml" | "package.json" | "pyproject.toml" | "go.mod" | "requirements.txt"
            ) || low.ends_with(".csproj")
                || low.ends_with(".sln")
            {
                if manifests.len() < 20 {
                    manifests.push(path.to_string_lossy().to_string());
                }
            }
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("other")
                .to_ascii_lowercase();
            *ext_counts.entry(ext).or_insert(0) += 1;
        }
    }
}

/// Çalışma klasörünü tarayıp teknoloji yığını, dosya dağılımı ve manifest özetini çıkarır (0 ek VRAM).
pub fn analyze_project(root: &Path) -> Value {
    if !root.is_dir() {
        return json!({ "ok": false, "error": format!("Klasör bulunamadı: {}", root.display()) });
    }
    let rules = load_gitignore_rules(root);
    let mut ext_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut top_dirs: Vec<String> = Vec::new();
    let mut manifests: Vec<String> = Vec::new();
    let mut total_files: usize = 0;
    let mut skipped_gitignore: usize = 0;
    walk_project_stats(
        root,
        root,
        0,
        &rules,
        &mut ext_counts,
        &mut top_dirs,
        &mut manifests,
        &mut total_files,
        &mut skipped_gitignore,
    );

    let mut stack: Vec<&'static str> = Vec::new();
    if manifests.iter().any(|m| m.ends_with("Cargo.toml")) {
        stack.push("Rust");
    }
    if manifests.iter().any(|m| m.ends_with("package.json")) {
        stack.push("Node.js / JS / TS");
    }
    if manifests
        .iter()
        .any(|m| m.ends_with("pyproject.toml") || m.ends_with("requirements.txt"))
    {
        stack.push("Python");
    }
    if manifests.iter().any(|m| m.ends_with(".csproj") || m.ends_with(".sln")) {
        stack.push("C# / .NET");
    }
    if manifests.iter().any(|m| m.ends_with("go.mod")) {
        stack.push("Go");
    }

    let mut top_exts: Vec<(String, usize)> = ext_counts.into_iter().collect();
    top_exts.sort_by(|a, b| b.1.cmp(&a.1));
    top_exts.truncate(12);
    top_dirs.sort();

    json!({
        "ok": true,
        "root": root.display().to_string(),
        "tech_stack": stack,
        "total_files_scanned": total_files,
        "truncated": total_files >= 4000,
        "skipped_by_gitignore": skipped_gitignore,
        "gitignore_rules_loaded": rules.len(),
        "top_directories": top_dirs,
        "manifests": manifests,
        "extensions": top_exts.into_iter().map(|(e, c)| json!({ "ext": e, "count": c })).collect::<Vec<_>>()
    })
}

/// `tools/ast-grep/sg.exe` üzerinden sıfır-Python yapısal AST kod araması çalıştırır.
pub fn run_ast_grep(
    root: &Path,
    pattern: &str,
    lang: &str,
    target_path: Option<&Path>,
    max_matches: usize,
) -> Result<Value, String> {
    let pat = pattern.trim();
    if pat.is_empty() {
        return Err("AST pattern gerekli (ör. 'fn $NAME($$$)').".into());
    }
    let ag_dir = root.join("tools").join("ast-grep");
    let sg_exe = if ag_dir.join("ast-grep.exe").is_file() {
        ag_dir.join("ast-grep.exe")
    } else {
        ag_dir.join("sg.exe")
    };
    if !sg_exe.is_file() {
        return Err(format!("ast-grep.exe bulunamadı: {}", sg_exe.display()));
    }
    let search_path = target_path.unwrap_or(root);
    let mut cmd = Command::new(&sg_exe);
    cmd.args(["run", "--pattern", pat, "--json=compact"]);
    if !lang.trim().is_empty() {
        cmd.args(["--lang", lang.trim()]);
    }
    cmd.arg(search_path);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd.output().map_err(|e| format!("sg.exe çalıştırma hatası: {e}"))?;
    if !out.status.success() && out.status.code() != Some(1) {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(format!("sg.exe hata kodu {:?}: {stderr}", out.status.code()));
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let parsed: Vec<Value> = serde_json::from_str(&stdout).unwrap_or_default();
    let total = parsed.len();
    let compact: Vec<Value> = parsed
        .into_iter()
        .take(max_matches.clamp(1, 50))
        .map(|m| {
            json!({
                "file": m.get("file").and_then(|v| v.as_str()).unwrap_or(""),
                "line": m.pointer("/range/start/line").and_then(|v| v.as_u64()).map(|l| l + 1).unwrap_or(0),
                "text": m.get("text").and_then(|v| v.as_str()).unwrap_or("").chars().take(180).collect::<String>()
            })
        })
        .collect();
    Ok(json!({
        "ok": true,
        "pattern": pat,
        "total_matches": total,
        "matches": compact
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analyze_project_detects_rust_and_manifests() {
        let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let res = analyze_project(crate_dir);
        assert_eq!(res["ok"], json!(true));
        let stack = res["tech_stack"].as_array().unwrap();
        assert!(stack.iter().any(|v| v.as_str() == Some("Rust")));
        assert!(res["total_files_scanned"].as_u64().unwrap_or(0) > 0);
        let manifests = res["manifests"].as_array().unwrap();
        assert!(manifests.iter().any(|v| v.as_str().unwrap_or("").ends_with("Cargo.toml")));
    }

    #[test]
    fn run_ast_grep_rejects_empty_and_finds_matches() {
        let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let root_dir = crate_dir.join("..").join("..").join("..");
        assert!(run_ast_grep(&root_dir, "", "rust", None, 5).is_err());
        let file = crate_dir.join("src").join("project_intel.rs");
        let res = run_ast_grep(&root_dir, "json!($$$)", "rust", Some(&file), 10).unwrap();
        assert_eq!(res["ok"], json!(true));
        assert!(res["total_matches"].as_u64().unwrap_or(0) >= 3);
    }

    #[test]
    fn analyze_project_respects_gitignore_rules() {
        let tmp = std::env::temp_dir().join(format!("minus_gi_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("ignored_cache")).unwrap();
        fs::create_dir_all(tmp.join("src")).unwrap();
        fs::write(tmp.join(".gitignore"), "ignored_cache/\n*.tmp\n").unwrap();
        fs::write(tmp.join("ignored_cache").join("big.rs"), "fn a() {}").unwrap();
        fs::write(tmp.join("noise.tmp"), "junk").unwrap();
        fs::write(tmp.join("src").join("main.rs"), "fn main() {}").unwrap();

        let res = analyze_project(&tmp);
        assert_eq!(res["ok"], json!(true));
        assert_eq!(res["total_files_scanned"], json!(1));
        assert_eq!(res["skipped_by_gitignore"], json!(2));
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn analyze_project_handles_evil_gitignore_turkish_utf8_and_deep_nesting() {
        let missing = Path::new("C:\\__olmayan_minus_klasor_xyz__");
        assert_eq!(analyze_project(missing)["ok"], json!(false));

        let tmp = std::env::temp_dir().join(format!("minus_evil_gi_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("src").join("nested_junk")).unwrap();
        fs::create_dir_all(tmp.join("app_logs")).unwrap();
        fs::write(
            tmp.join(".gitignore"),
            "# yorum\r\n!keep.rs\r\n**/nested_junk/\r\napp_logs/*.log\r\n*.bak\r\n",
        )
        .unwrap();
        fs::write(tmp.join("src").join("çalışma_notu.rs"), "fn turkce() {}").unwrap();
        fs::write(tmp.join("src").join("şifreler.bak"), "secret").unwrap();
        fs::write(tmp.join("src").join("nested_junk").join("skip.rs"), "fn s() {}").unwrap();
        fs::write(tmp.join("app_logs").join("app.log"), "line").unwrap();

        // Derinlik sınırı (depth > 6) çökmeden durmalı
        let mut deep = tmp.join("deep");
        for i in 0..10 {
            deep = deep.join(format!("d{i}"));
        }
        fs::create_dir_all(&deep).unwrap();
        fs::write(deep.join("too_deep.rs"), "fn d() {}").unwrap();

        let res = analyze_project(&tmp);
        assert_eq!(res["ok"], json!(true));
        // Sadece çalışma_notu.rs taranmalı (şifreler.bak, nested_junk, app.log ve depth>6 hariç)
        assert_eq!(res["total_files_scanned"], json!(1));
        assert_eq!(res["skipped_by_gitignore"], json!(3));
        let _ = fs::remove_dir_all(&tmp);
    }
}

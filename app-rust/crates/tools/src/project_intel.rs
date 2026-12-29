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

struct GitignoreRule {
    pattern: String,
    negated: bool,
}

/// `.gitignore` kurallarını yükler (dizin, dosya adı, `*.uzantı`, `**/`, `!negation` ve göreli yol kalıpları).
fn load_gitignore_rules(root: &Path) -> Vec<GitignoreRule> {
    let Ok(raw) = fs::read_to_string(root.join(".gitignore")) else {
        return Vec::new();
    };
    raw.lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| {
            let (negated, body) = match l.strip_prefix('!') {
                Some(rest) => (true, rest.trim()),
                None => (false, l),
            };
            let mut s = body.replace('\\', "/");
            while let Some(rest) = s.strip_prefix("**/") {
                s = rest.to_string();
            }
            let cleaned = s.trim_start_matches('/').trim_end_matches('/').to_string();
            if cleaned.is_empty() {
                None
            } else {
                Some(GitignoreRule {
                    pattern: cleaned,
                    negated,
                })
            }
        })
        .collect()
}

fn rule_matches(name: &str, rel_path: &str, rule: &str) -> bool {
    if let Some(suffix) = rule.strip_prefix('*') {
        !suffix.contains('/') && name.ends_with(suffix)
    } else if let Some((dir_part, pat_part)) = rule.split_once("/*") {
        rel_path
            .rsplit_once('/')
            .is_some_and(|(parent, _)| parent == dir_part && name.ends_with(pat_part))
    } else if rule.contains('/') {
        rel_path == rule || rel_path.starts_with(&format!("{rule}/"))
    } else {
        name.eq_ignore_ascii_case(rule)
    }
}

fn matches_gitignore(name: &str, rel_path: &str, rules: &[GitignoreRule]) -> bool {
    let mut ignored = false;
    for r in rules {
        if rule_matches(name, rel_path, &r.pattern) {
            ignored = !r.negated;
        }
    }
    ignored
}

#[derive(Default)]
struct ProjectWalkState {
    ext_counts: BTreeMap<String, usize>,
    top_dirs: Vec<String>,
    manifests: Vec<String>,
    total_files: usize,
    skipped_gitignore: usize,
}

fn walk_project_stats(
    root: &Path,
    dir: &Path,
    depth: usize,
    rules: &[GitignoreRule],
    state: &mut ProjectWalkState,
) {
    if depth > 6 || state.total_files >= 4000 {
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
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        let rel = path
            .strip_prefix(root)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| name.clone());
        if matches_gitignore(&name, &rel, rules) {
            state.skipped_gitignore += 1;
            continue;
        }
        if meta.is_dir() {
            if SKIP_DIRS.iter().any(|s| s.eq_ignore_ascii_case(&name)) {
                continue;
            }
            if depth == 0 {
                state.top_dirs.push(name);
            }
            walk_project_stats(root, &path, depth + 1, rules, state);
        } else if meta.is_file() {
            state.total_files += 1;
            let low = name.to_ascii_lowercase();
            if (matches!(
                low.as_str(),
                "cargo.toml" | "package.json" | "pyproject.toml" | "go.mod" | "requirements.txt"
            ) || low.ends_with(".csproj")
                || low.ends_with(".sln"))
                && state.manifests.len() < 20
            {
                state.manifests.push(path.to_string_lossy().to_string());
            }
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("other")
                .to_ascii_lowercase();
            *state.ext_counts.entry(ext).or_insert(0) += 1;
        }
    }
}

/// Çalışma klasörünü tarayıp teknoloji yığını, dosya dağılımı ve manifest özetini çıkarır (0 ek VRAM).
pub fn analyze_project(root: &Path) -> Value {
    if !root.is_dir() {
        return json!({ "ok": false, "error": format!("Klasör bulunamadı: {}", root.display()) });
    }
    let rules = load_gitignore_rules(root);
    let mut state = ProjectWalkState::default();
    walk_project_stats(root, root, 0, &rules, &mut state);
    let ProjectWalkState {
        ext_counts,
        mut top_dirs,
        manifests,
        total_files,
        skipped_gitignore,
    } = state;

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
    top_exts.sort_by_key(|a| std::cmp::Reverse(a.1));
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
    cmd.arg("--").arg(search_path);
    cmd.stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("sg.exe çalıştırma hatası: {e}"))?;
    let mut stdout_pipe = child.stdout.take();
    let mut stderr_pipe = child.stderr.take();
    let stdout_thread = std::thread::spawn(move || {
        use std::io::Read;
        let mut buf = Vec::new();
        if let Some(ref mut r) = stdout_pipe {
            let _ = r.read_to_end(&mut buf);
        }
        buf
    });
    let stderr_thread = std::thread::spawn(move || {
        use std::io::Read;
        let mut buf = Vec::new();
        if let Some(ref mut r) = stderr_pipe {
            let _ = r.read_to_end(&mut buf);
        }
        buf
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("ast-grep 20 sn zaman aşımına uğradı.".into());
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("sg.exe bekleme hatası: {e}"));
            }
        }
    };
    let stdout_bytes = stdout_thread.join().unwrap_or_default();
    let stderr_bytes = stderr_thread.join().unwrap_or_default();
    if !status.success() && status.code() != Some(1) {
        let stderr = String::from_utf8_lossy(&stderr_bytes).trim().to_string();
        let detail = if stderr.is_empty() { "bilinmeyen hata" } else { &stderr };
        return Err(format!("sg.exe hata kodu {:?}: {detail}", status.code()));
    }
    let stdout = String::from_utf8_lossy(&stdout_bytes);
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

    #[test]
    fn analyze_project_supports_gitignore_negation_rules() {
        let tmp = std::env::temp_dir().join(format!("minus_gi_neg_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("src")).unwrap();
        fs::write(tmp.join(".gitignore"), "*.log\n!important.log\n").unwrap();
        fs::write(tmp.join("src").join("drop.log"), "drop").unwrap();
        fs::write(tmp.join("src").join("important.log"), "keep").unwrap();

        let res = analyze_project(&tmp);
        assert_eq!(res["ok"], json!(true));
        assert_eq!(res["total_files_scanned"], json!(1));
        assert_eq!(res["skipped_by_gitignore"], json!(1));
        let _ = fs::remove_dir_all(&tmp);
    }
}

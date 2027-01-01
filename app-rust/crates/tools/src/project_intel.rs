use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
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
    dir_prefix: String,
}

/// `.gitignore` kurallarını yükler (dizin, dosya adı, `*.uzantı`, `**/`, `!negation`, genel `*` glob ve göreli yol kalıpları).
fn load_gitignore_rules_for(dir: &Path, dir_prefix: &str) -> Vec<GitignoreRule> {
    const MAX_GITIGNORE_BYTES: u64 = 1024 * 1024;
    let gi_path = dir.join(".gitignore");
    if fs::metadata(&gi_path).map(|m| m.len() > MAX_GITIGNORE_BYTES).unwrap_or(true) {
        return Vec::new();
    }
    let Ok(raw) = fs::read_to_string(&gi_path) else {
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
                    dir_prefix: dir_prefix.to_string(),
                })
            }
        })
        .collect()
}

fn load_gitignore_rules(root: &Path) -> Vec<GitignoreRule> {
    load_gitignore_rules_for(root, "")
}

/// Basit `*` ve `?` joker karakter eşleştiricisi (case-insensitive ASCII).
fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().map(|c| c.to_ascii_lowercase()).collect();
    let t: Vec<char> = text.chars().map(|c| c.to_ascii_lowercase()).collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star_idx, mut match_idx) = (None::<usize>, 0usize);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star_idx = Some(pi);
            match_idx = ti;
            pi += 1;
        } else if let Some(si) = star_idx {
            pi = si + 1;
            match_idx += 1;
            ti = match_idx;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

fn rule_matches(name: &str, rel_path: &str, rule: &str) -> bool {
    if rule.contains('/') {
        if rule.contains('*') || rule.contains('?') {
            glob_match(rule, rel_path)
        } else {
            rel_path.eq_ignore_ascii_case(rule)
                || rel_path
                    .to_ascii_lowercase()
                    .starts_with(&format!("{}/", rule.to_ascii_lowercase()))
        }
    } else if rule.contains('*') || rule.contains('?') {
        glob_match(rule, name)
    } else {
        name.eq_ignore_ascii_case(rule)
    }
}

fn matches_gitignore(name: &str, rel_path: &str, rules: &[GitignoreRule]) -> bool {
    let mut ignored = false;
    for r in rules {
        let local_rel = if r.dir_prefix.is_empty() {
            rel_path
        } else if let Some(rest) = rel_path.strip_prefix(&format!("{}/", r.dir_prefix)) {
            rest
        } else {
            continue;
        };
        if rule_matches(name, local_rel, &r.pattern) {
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
    manifests_truncated: bool,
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
    // Alt dizinlerdeki yerel `.gitignore` kurallarını da kapsama ekle.
    let sub_rules: Option<Vec<GitignoreRule>> = if depth > 0 {
        let rel_dir = dir
            .strip_prefix(root)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        let extra = load_gitignore_rules_for(dir, &rel_dir);
        if extra.is_empty() {
            None
        } else {
            let mut combined: Vec<GitignoreRule> = rules
                .iter()
                .map(|r| GitignoreRule {
                    pattern: r.pattern.clone(),
                    negated: r.negated,
                    dir_prefix: r.dir_prefix.clone(),
                })
                .collect();
            combined.extend(extra);
            Some(combined)
        }
    } else {
        None
    };
    let active_rules: &[GitignoreRule] = sub_rules.as_deref().unwrap_or(rules);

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
        if matches_gitignore(&name, &rel, active_rules) {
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
            walk_project_stats(root, &path, depth + 1, active_rules, state);
        } else if meta.is_file() {
            state.total_files += 1;
            let low = name.to_ascii_lowercase();
            if matches!(
                low.as_str(),
                "cargo.toml" | "package.json" | "pyproject.toml" | "go.mod" | "requirements.txt"
            ) || low.ends_with(".csproj")
                || low.ends_with(".sln")
            {
                if state.manifests.len() < 20 {
                    state.manifests.push(path.to_string_lossy().to_string());
                } else {
                    state.manifests_truncated = true;
                }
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
        manifests_truncated,
        total_files,
        skipped_gitignore,
    } = state;

    let manifest_names: Vec<String> = manifests
        .iter()
        .filter_map(|m| Path::new(m).file_name().and_then(|n| n.to_str()))
        .map(|n| n.to_ascii_lowercase())
        .collect();
    let mut stack: Vec<&'static str> = Vec::new();
    if manifest_names.iter().any(|m| m == "cargo.toml") {
        stack.push("Rust");
    }
    if manifest_names.iter().any(|m| m == "package.json") {
        stack.push("Node.js / JS / TS");
    }
    if manifest_names
        .iter()
        .any(|m| m == "pyproject.toml" || m == "requirements.txt")
    {
        stack.push("Python");
    }
    if manifest_names
        .iter()
        .any(|m| m.ends_with(".csproj") || m.ends_with(".sln"))
    {
        stack.push("C# / .NET");
    }
    if manifest_names.iter().any(|m| m == "go.mod") {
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
        "manifests_truncated": manifests_truncated,
        "skipped_by_gitignore": skipped_gitignore,
        "gitignore_rules_loaded": rules.len(),
        "top_directories": top_dirs,
        "manifests": manifests,
        "extensions": top_exts.into_iter().map(|(e, c)| json!({ "ext": e, "count": c })).collect::<Vec<_>>()
    })
}

/// `tools/ast-grep/sg.exe` üzerinden sıfır-Python yapısal AST kod araması çalıştırır.
/// `lang` verilip hiç eşleşme çıkmazsa (ör. JS dosyalarında `ts`) dil dosya uzantısından seçilerek yeniden aranır.
/// Hedefin izinli olup olmadığına çağıran karar verir.
pub fn run_ast_grep(
    root: &Path,
    pattern: &str,
    lang: &str,
    target: &Path,
    max_matches: usize,
    blocked: &dyn Fn(&Path) -> bool,
) -> Result<Value, String> {
    let first = run_ast_grep_once(root, pattern, lang, target, max_matches, blocked)?;
    if lang.trim().is_empty() || first["total_matches"] != json!(0) {
        return Ok(first);
    }
    let mut any = run_ast_grep_once(root, pattern, "", target, max_matches, blocked)?;
    if any["total_matches"] != json!(0) {
        any["note"] = json!(format!("no match with lang='{}'; these matches come from the other languages in this path", lang.trim()));
    }
    Ok(any)
}

fn run_ast_grep_once(root: &Path, pattern: &str, lang: &str, target: &Path, max_matches: usize, blocked: &dyn Fn(&Path) -> bool) -> Result<Value, String> {
    let pat = pattern.trim();
    if pat.is_empty() {
        return Err("AST pattern gerekli (ör. 'fn $NAME($$$) { $$$ }').".into());
    }
    let canon_root = fs::canonicalize(root)
        .map_err(|e| format!("Çalışma alanı kökü çözülemedi ({}): {e}", root.display()))?;
    let candidates: &[&str] = if cfg!(windows) {
        &["ast-grep.exe", "sg.exe"]
    } else {
        &["ast-grep", "sg"]
    };
    // Önce güvenilir yürütülebilir dizini (current_exe().parent()/tools/ast-grep),
    // yoksa çalışma alanı kökü (root/tools/ast-grep) üzerinden çözümle.
    let mut trusted_roots: Vec<PathBuf> = Vec::new();
    if let Ok(exe_dir) = std::env::current_exe().and_then(|p| {
        p.parent()
            .map(Path::to_path_buf)
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "exe parent yok"))
    })
        && let Ok(canon_exe_dir) = fs::canonicalize(exe_dir)
    {
        trusted_roots.push(canon_exe_dir);
    }
    trusted_roots.push(canon_root.clone());

    let mut found: Option<(PathBuf, PathBuf)> = None;
    'outer: for tr in &trusted_roots {
        let ag_dir = tr.join("tools").join("ast-grep");
        for name in candidates {
            let p = ag_dir.join(name);
            if p.is_file() {
                found = Some((p, tr.clone()));
                break 'outer;
            }
        }
    }
    let Some((sg_exe, sg_trust_root)) = found else {
        let fallback = root.join("tools").join("ast-grep").join(candidates[candidates.len() - 1]);
        return Err(format!("ast-grep kurulu değil ({}). Bunun yerine search_files kullan.", fallback.display()));
    };
    let sg_meta = fs::symlink_metadata(&sg_exe)
        .map_err(|e| format!("ast-grep meta verisi okunamadı: {e}"))?;
    if sg_meta.file_type().is_symlink() {
        return Err("Güvenlik engeli: ast-grep ikilisi sembolik bağ (symlink) olamaz.".into());
    }
    let canon_sg = fs::canonicalize(&sg_exe)
        .map_err(|e| format!("ast-grep yolu çözülemedi: {e}"))?;
    if !canon_sg.starts_with(&sg_trust_root) {
        return Err("Güvenlik engeli: ast-grep ikilisi güvenilir dizin dışında.".into());
    }
    let search_path = fs::canonicalize(target)
        .map_err(|e| format!("Arama yolu çözülemedi ({}): {e}", target.display()))?;
    let mut cmd = Command::new(&canon_sg);
    cmd.args(["run", "--pattern", pat, "--json=compact"]);
    if !lang.trim().is_empty() {
        cmd.args(["--lang", lang.trim()]);
    }
    cmd.arg("--").arg(&search_path);
    cmd.stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("sg.exe çalıştırma hatası: {e}"))?;
    const MAX_AST_GREP_BYTES: usize = 8 * 1024 * 1024;
    fn spawn_limited_reader<R: std::io::Read + Send + 'static>(pipe: Option<R>) -> std::thread::JoinHandle<(Vec<u8>, bool)> {
        std::thread::spawn(move || {
            use std::io::Read;
            let mut buf = Vec::new();
            let mut truncated = false;
            if let Some(mut r) = pipe {
                let _ = r.by_ref().take((MAX_AST_GREP_BYTES + 1) as u64).read_to_end(&mut buf);
                if buf.len() > MAX_AST_GREP_BYTES {
                    buf.truncate(MAX_AST_GREP_BYTES);
                    truncated = true;
                }
                let _ = std::io::copy(&mut r, &mut std::io::sink());
            }
            (buf, truncated)
        })
    }
    let stdout_thread = spawn_limited_reader(child.stdout.take());
    let stderr_thread = spawn_limited_reader(child.stderr.take());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    minus_core::kill_process_tree(&mut child);
                    let _ = stdout_thread.join();
                    let _ = stderr_thread.join();
                    return Err("ast-grep 20 sn zaman aşımına uğradı.".into());
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            Err(e) => {
                minus_core::kill_process_tree(&mut child);
                let _ = stdout_thread.join();
                let _ = stderr_thread.join();
                return Err(format!("sg.exe bekleme hatası: {e}"));
            }
        }
    };
    let (stdout_bytes, stdout_truncated) = stdout_thread.join().unwrap_or_default();
    let (stderr_bytes, _) = stderr_thread.join().unwrap_or_default();
    if !status.success() && status.code() != Some(1) {
        let stderr = String::from_utf8_lossy(&stderr_bytes).trim().to_string();
        let detail = if stderr.is_empty() { "bilinmeyen hata" } else { &stderr };
        return Err(format!("sg.exe hata kodu {:?}: {detail}", status.code()));
    }
    let mut parsed = parse_ast_grep_stdout(&stdout_bytes, stdout_truncated)?;
    parsed.retain(|m| m.get("file").and_then(|v| v.as_str()).is_some_and(|f| !blocked(Path::new(f))));
    let total = parsed.len();
    // Bozuk desen hiçbir şeyle eşleşmez; "sonuç yok" demek kodda bulunmadığını söylemek olurdu.
    if total == 0 && String::from_utf8_lossy(&stderr_bytes).contains("ERROR node") {
        return Err(format!("pattern bu dilde geçerli bir kod parçası değil: {pat}. Tam bir yapı yaz (ör. 'fn $NAME($$$) {{ $$$ }}', '$A.unwrap()') ya da search_files kullan."));
    }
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

fn parse_ast_grep_stdout(stdout_bytes: &[u8], stdout_truncated: bool) -> Result<Vec<Value>, String> {
    let stdout = String::from_utf8_lossy(stdout_bytes);
    if stdout.trim().is_empty() {
        Ok(Vec::new())
    } else if stdout_truncated {
        Err("ast-grep çıktısı 8 MiB güvenlik sınırını aştı; pattern'i daraltın.".into())
    } else {
        serde_json::from_str(&stdout).map_err(|e| format!("ast-grep JSON ayrıştırma hatası: {e}"))
    }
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
        assert!(run_ast_grep(&root_dir, "", "rust", &root_dir, 5, &|_| false).is_err());
        let file = crate_dir.join("src").join("project_intel.rs");
        let res = run_ast_grep(&root_dir, "json!($$$)", "rust", &file, 10, &|_| false).unwrap();
        assert_eq!(res["ok"], json!(true));
        assert!(res["total_matches"].as_u64().unwrap_or(0) >= 3);
    }

    #[test]
    fn run_ast_grep_recovers_from_a_wrong_language_and_hides_blocked_files() {
        let root_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("..");
        let dir = std::env::temp_dir().join(format!("minus_ag_lang_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("a.js"), "const x = JSON.parse(s);\n").unwrap();
        fs::write(dir.join("gizli.js"), "const y = JSON.parse(t);\n").unwrap();
        let blocked = |p: &Path| p.ends_with("gizli.js");
        let run = |lang: &str| run_ast_grep(&root_dir, "JSON.parse($A)", lang, &dir, 10, &blocked).unwrap();
        for lang in ["js", ""] {
            assert_eq!(run(lang)["total_matches"], json!(1));
            assert!(run(lang).get("note").is_none());
        }
        for broken in ["fn (", "foo bar baz("] {
            let found = run_ast_grep(&root_dir, broken, "js", &dir, 10, &blocked);
            assert!(found.as_ref().is_err_and(|e| e.contains("geçerli bir kod")), "{broken}: {found:?}");
        }
        let wrong = run("ts");
        assert_eq!(wrong["total_matches"], json!(1));
        assert!(wrong["note"].as_str().unwrap().contains("lang='ts'"));
        let _ = fs::remove_dir_all(&dir);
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

    #[test]
    fn ast_grep_stdout_rejects_malformed_json_and_truncation() {
        assert!(parse_ast_grep_stdout(b"   \n ", false).unwrap().is_empty());
        let bad_json = parse_ast_grep_stdout(b"not valid json [", false)
            .expect_err("Non-empty invalid JSON stdout must return Err, not Ok(0 matches)");
        assert!(bad_json.contains("JSON ayrıştırma hatası"), "err={bad_json}");

        let trunc_err = parse_ast_grep_stdout(b"[{\"file\":\"a.rs\"}]", true)
            .expect_err("Truncated >8 MiB stdout must return Err");
        assert!(trunc_err.contains("8 MiB"), "err={trunc_err}");
    }

    #[test]
    fn p04_project_intel_case_insensitive_manifests_truncation_and_sub_gitignore() {
        let tmp = std::env::temp_dir().join(format!("minus_p04_pi_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("sub")).unwrap();
        // Büyük/küçük harf duyarsız manifest tespiti
        fs::write(tmp.join("cargo.toml"), "[package]\nname = \"a\"\n").unwrap();
        fs::write(tmp.join("PACKAGE.JSON"), "{}").unwrap();
        fs::write(tmp.join("Go.Mod"), "module x").unwrap();
        // Kök .gitignore wildcard glob + alt dizin .gitignore kapsamı
        fs::write(tmp.join(".gitignore"), "temp_*.log\n").unwrap();
        fs::write(tmp.join("temp_debug.log"), "skip").unwrap();
        fs::write(tmp.join("root.secret"), "keep in root").unwrap();
        fs::write(tmp.join("sub").join(".gitignore"), "*.secret\n").unwrap();
        fs::write(tmp.join("sub").join("hidden.secret"), "skip in sub").unwrap();

        let res = analyze_project(&tmp);
        assert_eq!(res["ok"], json!(true));
        let stack = res["tech_stack"].as_array().unwrap();
        assert!(stack.iter().any(|v| v == "Rust"), "cargo.toml Rust olarak tanınmalı: {stack:?}");
        assert!(stack.iter().any(|v| v == "Node.js / JS / TS"), "PACKAGE.JSON Node olarak tanınmalı: {stack:?}");
        assert!(stack.iter().any(|v| v == "Go"), "Go.Mod Go olarak tanınmalı: {stack:?}");
        assert_eq!(res["manifests_truncated"], json!(false));
        assert_eq!(res["skipped_by_gitignore"], json!(2), "temp_debug.log ve sub/hidden.secret atlanmalı");

        // >20 manifest tavanında manifests_truncated = true
        for i in 0..22 {
            let d = tmp.join(format!("pkg_{i}"));
            fs::create_dir_all(&d).unwrap();
            fs::write(d.join("Cargo.toml"), "[package]").unwrap();
        }
        let res2 = analyze_project(&tmp);
        assert_eq!(res2["manifests"].as_array().unwrap().len(), 20);
        assert_eq!(res2["manifests_truncated"], json!(true));

        let _ = fs::remove_dir_all(&tmp);
    }
}

//! Değişen Rust ve TypeScript dosyalarını projenin kendi derleyicisiyle denetler.
//!
//! `cargo check` projenin derleme betiklerini, `tsc` da projenin kendi paketini çalıştırır. Bu yüzden
//! derleyici yalnızca proje bu bilgisayarda daha önce derlenmişse (`target`, `node_modules`) çağrılır;
//! öteki Rust dosyalarının sözdizimine kod çalıştırmayan `rustfmt` bakar. İnternete çıkılmaz.

use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Bir derleyicinin en uzun süresi; aşılırsa dosya "denetlenmedi" sayılır.
const COMPILER_LIMIT: Duration = Duration::from_secs(60);
pub(crate) const SYNTAX_LIMIT: Duration = Duration::from_secs(5);
const MAX_ERRORS: usize = 5;
const MAX_ERROR_CHARS: usize = 600;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Clean(&'static str),
    /// Derleyicinin adı ve hatalar.
    Broken(&'static str, String),
    Unchecked(String),
}

pub(crate) struct Finished {
    pub ok: bool,
    pub out: String,
    pub err: String,
}

pub(crate) enum Ran {
    Done(Finished),
    Missing,
    Stopped(&'static str),
}

/// Değişen `.rs`, `.ts` ve `.tsx` dosyalarının sonucu. `cancelled` doğru dönerse çalışan derleyici kapatılır.
pub fn check(files: &[PathBuf], cancelled: &dyn Fn() -> bool) -> HashMap<PathBuf, Outcome> {
    let mut result = HashMap::new();
    let mut crates: HashMap<PathBuf, Vec<PathBuf>> = HashMap::new();
    let mut ts_projects: HashMap<PathBuf, Vec<PathBuf>> = HashMap::new();
    for file in files {
        match extension(file).as_str() {
            "rs" => {
                let root = ancestor_with(file, "Cargo.toml");
                if let Some(root) = root.as_ref().filter(|r| built_before(r)) {
                    crates.entry(root.clone()).or_default().push(file.clone());
                } else {
                    result.insert(file.clone(), rust_syntax(file, root.as_deref(), cancelled));
                }
            }
            "ts" | "tsx" | "mts" | "cts" => match ancestor_with(file, "tsconfig.json") {
                Some(root) => ts_projects.entry(root).or_default().push(file.clone()),
                None => {
                    result.insert(file.clone(), Outcome::Unchecked("tsconfig.json yok".into()));
                }
            },
            _ => {}
        }
    }
    for (root, changed) in crates {
        let (errors, problem) = cargo_check(&root, &changed, cancelled);
        for file in changed {
            let outcome = match (errors.get(&file), &problem) {
                (Some(found), _) => Outcome::Broken("cargo check", join_errors(found)),
                (None, None) => Outcome::Clean("cargo check"),
                // Derleyici sonuna kadar gidemediyse en azından sözdizimine bakılır.
                (None, Some(reason)) => match rust_syntax(&file, Some(&root), cancelled) {
                    Outcome::Broken(tool, text) => Outcome::Broken(tool, text),
                    _ => Outcome::Unchecked(reason.clone()),
                },
            };
            result.insert(file, outcome);
        }
    }
    for (root, changed) in ts_projects {
        let (errors, problem) = tsc(&root, &changed, cancelled);
        for file in changed {
            let outcome = match (errors.get(&file), &problem) {
                (Some(found), _) => Outcome::Broken("tsc", join_errors(found)),
                (None, None) => Outcome::Clean("tsc"),
                (None, Some(reason)) => Outcome::Unchecked(reason.clone()),
            };
            result.insert(file, outcome);
        }
    }
    result
}

fn extension(path: &Path) -> String {
    path.extension().and_then(OsStr::to_str).unwrap_or_default().to_ascii_lowercase()
}

fn ancestor_with(file: &Path, name: &str) -> Option<PathBuf> {
    file.ancestors().skip(1).find(|dir| dir.join(name).is_file()).map(Path::to_path_buf)
}

/// Proje (ya da içinde olduğu çalışma alanı) bu bilgisayarda derlenmiş mi?
fn built_before(root: &Path) -> bool {
    root.ancestors()
        .take_while(|dir| *dir == root || dir.join("Cargo.toml").is_file() || dir.parent().is_some_and(|p| p.join("Cargo.toml").is_file()))
        .any(|dir| dir.join("target").join(".rustc_info.json").is_file())
}

fn join_errors(found: &[String]) -> String {
    let mut text = found.iter().take(MAX_ERRORS).cloned().collect::<Vec<_>>().join("\n");
    if found.len() > MAX_ERRORS {
        text.push_str(&format!("\n(+{} hata daha)", found.len() - MAX_ERRORS));
    }
    text
}

pub(crate) fn clip(text: &str) -> String {
    let text = text.trim();
    match text.char_indices().nth(MAX_ERROR_CHARS) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_string(),
    }
}

pub(crate) fn run(mut cmd: Command, input: Option<Vec<u8>>, limit: Duration, cancelled: &dyn Fn() -> bool) -> Ran {
    cmd.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let Ok(mut child) = cmd.spawn() else {
        return Ran::Missing;
    };
    minus_core::assign_child_to_global_job(&child);
    if let (Some(mut pipe), Some(input)) = (child.stdin.take(), input) {
        std::thread::spawn(move || {
            let _ = pipe.write_all(&input);
        });
    }
    // Borular ayrı okunur; dolan boru süreci kilitlerdi.
    fn drain(pipe: Option<impl Read + Send + 'static>) -> std::thread::JoinHandle<String> {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut bytes);
            }
            String::from_utf8_lossy(&bytes).into_owned()
        })
    }
    let (out, err) = (drain(child.stdout.take()), drain(child.stderr.take()));
    let deadline = Instant::now() + limit;
    let stopped = loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                return Ran::Done(Finished {
                    ok: status.success(),
                    out: out.join().unwrap_or_default(),
                    err: err.join().unwrap_or_default(),
                });
            }
            Ok(None) if cancelled() => break "durduruldu",
            Ok(None) if Instant::now() >= deadline => break "derleyici süresinde bitmedi",
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(_) => break "derleyici izlenemedi",
        }
    };
    minus_core::kill_process_tree(&mut child);
    Ran::Stopped(stopped)
}

fn rust_syntax(file: &Path, root: Option<&Path>, cancelled: &dyn Fn() -> bool) -> Outcome {
    let Ok(source) = fs::read(file) else {
        return Outcome::Unchecked("dosya okunamadı".into());
    };
    let edition = root
        .and_then(|dir| fs::read_to_string(dir.join("Cargo.toml")).ok())
        .and_then(|text| text.parse::<toml::Table>().ok())
        .and_then(|doc| doc.get("package")?.get("edition")?.as_str().map(str::to_string))
        .filter(|e| matches!(e.as_str(), "2015" | "2018" | "2021" | "2024"))
        .unwrap_or_else(|| "2021".into());
    let mut cmd = Command::new("rustfmt");
    cmd.args(["--edition", &edition, "--emit", "stdout"]);
    match run(cmd, Some(source), SYNTAX_LIMIT, cancelled) {
        Ran::Done(done) if !done.ok && done.err.contains("--> <stdin>") => {
            Outcome::Broken("rustfmt", clip(&done.err.replace("<stdin>", &file.file_name().unwrap_or_default().to_string_lossy())))
        }
        Ran::Done(done) if done.ok => Outcome::Unchecked("yalnız sözdizimine bakıldı; proje derlenmedi".into()),
        Ran::Done(_) | Ran::Missing => Outcome::Unchecked("Rust araçları yok".into()),
        Ran::Stopped(reason) => Outcome::Unchecked(reason.into()),
    }
}

type Errors = HashMap<PathBuf, Vec<String>>;

fn cargo_check(root: &Path, changed: &[PathBuf], cancelled: &dyn Fn() -> bool) -> (Errors, Option<String>) {
    let mut cmd = Command::new("cargo");
    cmd.current_dir(root).args(["check", "--offline", "--message-format=json"]).env("CARGO_TERM_COLOR", "never");
    let tests = changed.iter().any(|f| {
        f.strip_prefix(root).is_ok_and(|r| ["tests", "benches", "examples"].iter().any(|d| r.starts_with(d)))
            || fs::read_to_string(f).is_ok_and(|t| t.contains("#[cfg(test)]") || t.contains("#[test]"))
    });
    if tests {
        cmd.arg("--all-targets");
    }
    match run(cmd, None, COMPILER_LIMIT, cancelled) {
        Ran::Missing => (Errors::new(), Some("cargo bulunamadı".into())),
        Ran::Stopped(reason) => (Errors::new(), Some(format!("cargo check: {reason}"))),
        Ran::Done(done) => {
            let (errors, elsewhere) = cargo_errors(&done.out, root, changed);
            let problem = if done.ok {
                None
            } else if let Some(first) = elsewhere {
                Some(format!("projede bu dosyalarla ilgisi görünmeyen hata var: {first}"))
            } else if errors.is_empty() {
                let reason = done.err.lines().find(|l| l.starts_with("error")).unwrap_or("bilinmeyen hata");
                Some(format!("cargo check çalışmadı: {}", clip(reason)))
            } else {
                None
            };
            (errors, problem)
        }
    }
}

/// Hatayı, içinde geçen her değişen dosyaya yazar: bir işlevin imzası bozulunca hata çağıran dosyada
/// çıkar ama derleyici tanımın yerini de gösterir. İkinci değer, hiçbir değişen dosyaya değmeyen ilk hatadır.
fn cargo_errors(out: &str, root: &Path, changed: &[PathBuf]) -> (Errors, Option<String>) {
    let (mut errors, mut elsewhere, mut seen) = (Errors::new(), None, HashSet::new());
    for message in out.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()) {
        let message = &message["message"];
        let text = message["rendered"].as_str().unwrap_or_default();
        if message["level"] != "error" || message["spans"].as_array().is_none_or(Vec::is_empty) || !seen.insert(text.to_string()) {
            continue;
        }
        let children = message["children"].as_array().into_iter().flatten().flat_map(|c| c["spans"].as_array().into_iter().flatten());
        let named: HashSet<&str> = message["spans"].as_array().into_iter().flatten().chain(children).filter_map(|s| s["file_name"].as_str()).collect();
        let hit: Vec<&PathBuf> = changed.iter().filter(|file| named.iter().any(|name| same_file(root, name, file))).collect();
        if hit.is_empty() {
            elsewhere.get_or_insert_with(|| clip(text.lines().next().unwrap_or_default()));
        }
        for file in hit {
            errors.entry(file.clone()).or_default().push(clip(text));
        }
    }
    (errors, elsewhere)
}

/// Derleyicinin yazdığı ad, proje klasörüne ya da üstündeki çalışma alanına göredir.
fn same_file(root: &Path, name: &str, file: &Path) -> bool {
    let key = |p: &Path| p.to_string_lossy().replace('\\', "/").to_lowercase();
    let file = key(file);
    key(Path::new(name)) == file || root.ancestors().any(|dir| key(&dir.join(name)) == file)
}

fn tsc(root: &Path, changed: &[PathBuf], cancelled: &dyn Fn() -> bool) -> (Errors, Option<String>) {
    let Some(compiler) = root.ancestors().map(|dir| dir.join("node_modules/typescript/bin/tsc")).find(|p| p.is_file()) else {
        return (Errors::new(), Some("projede typescript paketi kurulu değil".into()));
    };
    let (mut errors, mut problem) = (Errors::new(), None);
    let started = Instant::now();
    for config in ts_configs(root) {
        let mut cmd = Command::new("node");
        cmd.current_dir(root).arg(&compiler).args(["--noEmit", "--pretty", "false", "-p"]).arg(&config);
        match run(cmd, None, COMPILER_LIMIT.saturating_sub(started.elapsed()), cancelled) {
            Ran::Missing => return (errors, Some("node bulunamadı".into())),
            Ran::Stopped(reason) => return (errors, Some(format!("tsc: {reason}"))),
            Ran::Done(done) => {
                let (found, elsewhere) = tsc_errors(&done.out, root, changed);
                if let Some(first) = elsewhere.filter(|_| !done.ok) {
                    problem.get_or_insert(format!("projede bu dosyalarla ilgisi görünmeyen hata var: {first}"));
                }
                for (file, mut list) in found {
                    let known = errors.entry(file).or_default();
                    list.retain(|e| !known.contains(e));
                    known.append(&mut list);
                }
            }
        }
    }
    (errors, problem)
}

/// Vite gibi araçların kök `tsconfig.json` dosyası boştur, asıl ayarlar `references` içindedir;
/// yalnızca kök denetlenirse hiçbir dosyaya bakılmaz.
fn ts_configs(root: &Path) -> Vec<PathBuf> {
    let main = root.join("tsconfig.json");
    let text = fs::read_to_string(&main).unwrap_or_default();
    let Some((_, references)) = text.split_once("\"references\"") else {
        return vec![main];
    };
    let references = references.split(']').next().unwrap_or_default();
    let mut configs: Vec<PathBuf> = references
        .split("\"path\"")
        .skip(1)
        .filter_map(|part| part.split('"').nth(1))
        .map(|path| {
            let path = root.join(path);
            if path.is_dir() { path.join("tsconfig.json") } else { path }
        })
        .filter(|path| path.is_file())
        .collect();
    let empty_root = text.split_once("\"files\"").is_some_and(|(_, rest)| {
        rest.trim_start_matches([':', ' ', '\r', '\n', '\t']).strip_prefix('[').is_some_and(|r| r.trim_start().starts_with(']'))
    });
    if !empty_root || configs.is_empty() {
        configs.insert(0, main);
    }
    configs
}

/// `src/a.ts(3,5): error TS2322: …` satırları. Hata başka dosyadaysa ve o dosya değişen dosyayı içe
/// aktarıyorsa değişen dosyaya yazılır.
fn tsc_errors(out: &str, root: &Path, changed: &[PathBuf]) -> (Errors, Option<String>) {
    let (mut errors, mut elsewhere) = (Errors::new(), None);
    for line in out.lines() {
        let Some((place, _)) = line.split_once(": error TS") else {
            continue;
        };
        let name = place.rsplit_once('(').map_or("", |(name, _)| name);
        let hit: Vec<&PathBuf> = changed.iter().filter(|file| !name.is_empty() && (same_file(root, name, file) || imports(&root.join(name), file))).collect();
        if hit.is_empty() {
            elsewhere.get_or_insert_with(|| clip(line));
        }
        for file in hit {
            errors.entry(file.clone()).or_default().push(clip(line));
        }
    }
    (errors, elsewhere)
}

fn imports(importer: &Path, file: &Path) -> bool {
    let stem = file.file_stem().and_then(OsStr::to_str).unwrap_or_default();
    let stem = if stem == "index" { file.parent().and_then(Path::file_name).and_then(OsStr::to_str).unwrap_or_default() } else { stem };
    !stem.is_empty()
        && fs::read_to_string(importer).is_ok_and(|text| {
            text.lines().filter(|l| l.contains("from") || l.contains("import") || l.contains("require")).any(|l| {
                l.split(['"', '\'']).any(|part| {
                    let last = part.rsplit('/').next().unwrap_or_default();
                    part.contains('/') && (last == stem || last.strip_prefix(stem).is_some_and(|rest| matches!(rest, ".js" | ".ts" | ".tsx" | ".jsx" | ".mjs")))
                })
            })
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("minus_derleyici_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src")).unwrap();
        dir
    }

    fn available(tool: &str) -> bool {
        Command::new(tool).arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
    }

    #[test]
    fn a_cargo_error_is_tied_to_the_changed_definition() {
        let root = temp("cargo_json");
        let (lib, main) = (root.join("src/lib.rs"), root.join("src/main.rs"));
        let line = serde_json::json!({"reason": "compiler-message", "message": {
            "level": "error", "rendered": "error[E0061]: bu işlev 2 değer ister\n --> src/main.rs:2:5\n",
            "spans": [{"file_name": "src/main.rs"}],
            "children": [{"spans": [{"file_name": "src\\lib.rs"}]}],
        }});
        let out = format!("{line}\n{line}\nbozuk satır\n");
        let (errors, elsewhere) = cargo_errors(&out, &root, std::slice::from_ref(&lib));
        assert_eq!(errors[&lib].len(), 1, "aynı hata bir kez yazılmalı");
        assert!(errors[&lib][0].contains("E0061") && elsewhere.is_none());
        let other = root.join("src/baska.rs");
        let (errors, elsewhere) = cargo_errors(&out, &root, &[other]);
        assert!(errors.is_empty() && elsewhere.unwrap().contains("E0061"));
        let (errors, _) = cargo_errors(&out, &root, std::slice::from_ref(&main));
        assert!(errors.contains_key(&main));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_tsc_error_in_an_importer_is_tied_to_the_changed_file() {
        let root = temp("tsc_cikti");
        fs::write(root.join("src/b.ts"), "import { f } from \"./a\";\nf(\"q\");\n").unwrap();
        fs::write(root.join("src/c.ts"), "export const a = 1;\n").unwrap();
        let out = "src/b.ts(2,3): error TS2345: olmaz\nsrc/c.ts(1,1): error TS1: başka\n  ayrıntı\n";
        let a = root.join("src/a.ts");
        let (errors, elsewhere) = tsc_errors(out, &root, std::slice::from_ref(&a));
        assert_eq!(errors[&a], ["src/b.ts(2,3): error TS2345: olmaz"]);
        assert!(elsewhere.unwrap().contains("c.ts"));
        fs::write(root.join("tsconfig.json"), "{\n  \"files\": [],\n  \"references\": [{ \"path\": \"./tsconfig.app.json\" }]\n}").unwrap();
        fs::write(root.join("tsconfig.app.json"), "{}").unwrap();
        assert_eq!(ts_configs(&root).len(), 1);
        assert!(ts_configs(&root)[0].ends_with("tsconfig.app.json"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_project_that_was_never_built_is_not_compiled() {
        let root = temp("derlenmemis");
        fs::write(root.join("Cargo.toml"), "[package]\nname = \"x\"\nversion = \"0.1.0\"\nedition = \"2021\"\nbuild = \"build.rs\"\n").unwrap();
        fs::write(root.join("build.rs"), "fn main() { std::fs::write(\"CALISTI\", \"\").unwrap(); }").unwrap();
        fs::write(root.join("src/lib.rs"), "pub fn a() -> u8 { \"x\" }\n").unwrap();
        fs::write(root.join("src/a.ts"), "const a: number = \"x\";\n").unwrap();
        let files = [root.join("src/lib.rs"), root.join("src/a.ts")];
        let found = check(&files, &|| false);
        assert!(files.iter().all(|f| matches!(found[f], Outcome::Unchecked(_))), "{found:?}");
        assert!(!root.join("CALISTI").exists());
        let _ = fs::remove_dir_all(&root);
    }

    /// Gerçek derleyiciyle; cargo kurulu değilse yapılacak iş yoktur.
    #[test]
    fn a_built_crate_is_checked_with_cargo() {
        if !available("cargo") || !available("rustfmt") {
            return;
        }
        let root = temp("gercek_cargo");
        fs::write(root.join("Cargo.toml"), "[package]\nname = \"ornek\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n").unwrap();
        let (lib, main) = (root.join("src/lib.rs"), root.join("src/main.rs"));
        fs::write(&lib, "pub fn topla(a: u8) -> u8 { a }\n").unwrap();
        fs::write(&main, "fn main() { ornek::topla(1); }\n").unwrap();
        assert!(matches!(check(std::slice::from_ref(&lib), &|| false)[&lib], Outcome::Unchecked(_)));
        fs::write(&lib, "pub fn topla(a: u8 -> u8 { a }\n").unwrap();
        assert!(matches!(check(std::slice::from_ref(&lib), &|| false)[&lib], Outcome::Broken("rustfmt", _)));
        fs::write(&lib, "pub fn topla(a: u8) -> u8 { a }\n").unwrap();
        assert!(Command::new("cargo").args(["check", "--offline", "-q"]).current_dir(&root).env_remove("CARGO_TARGET_DIR").status().unwrap().success());
        assert_eq!(check(std::slice::from_ref(&lib), &|| false)[&lib], Outcome::Clean("cargo check"));
        // İmza değişti: hata çağıran dosyada, sebebi değişen dosyada.
        fs::write(&lib, "pub fn topla(a: u8, b: u8) -> u8 { a + b }\n").unwrap();
        let found = check(std::slice::from_ref(&lib), &|| false);
        assert!(matches!(&found[&lib], Outcome::Broken("cargo check", text) if text.contains("E0061")), "{found:?}");
        assert!(matches!(check(std::slice::from_ref(&lib), &|| true)[&lib], Outcome::Unchecked(_)), "durdurunca beklememeli");
        let _ = fs::remove_dir_all(&root);
    }
}

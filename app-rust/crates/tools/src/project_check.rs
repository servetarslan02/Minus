//! Değişen Rust ve TypeScript dosyalarını projenin kendi derleyicisiyle denetler.
//!
//! `cargo check` projenin derleme betiklerini, `tsc` da projenin kendi paketini çalıştırır: indirilmiş bir
//! projede bu, yabancının kodunu çalıştırmaktır. Derleyici bu yüzden yalnızca kullanıcının izin verdiği
//! projelerde (`compiler_trust`) çağrılır; projenin içindeki hiçbir işaret izin yerine geçmez. Öteki Rust
//! dosyalarının sözdizimine kod çalıştırmayan `rustfmt` bakar. İnternete çıkılmaz.

use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

/// Bir denetimdeki bütün derleyicilerin toplam süresi; yetmeyen dosya "denetlenmedi" sayılır.
const COMPILER_LIMIT: Duration = Duration::from_secs(60);
pub(crate) const SYNTAX_LIMIT: Duration = Duration::from_secs(5);
/// Derleyici çıktıktan sonra arkada bıraktığı süreç boruyu açık tutuyorsa çıktının sonu bu kadar beklenir.
const LEFTOVER_WAIT: Duration = Duration::from_millis(500);
const MAX_ERRORS: usize = 5;
const MAX_ERROR_CHARS: usize = 600;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Clean(&'static str),
    /// Derleyicinin adı ve hatalar.
    Broken(&'static str, String),
    Unchecked(String),
    /// Derlenmesine izin verilmemiş projenin klasörü.
    NotAllowed(PathBuf),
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

/// Dosyayı denetlemek için kodu çalışacak olan projenin klasörü: Rust'ta çalışma alanının kökü,
/// TypeScript'te derleyicinin kurulu olduğu yer.
pub fn project_of(path: &Path) -> Option<PathBuf> {
    match extension(path).as_str() {
        "rs" => cargo_root(path).map(|(_, root)| root),
        _ if is_typescript(path) => ancestor_with(path, TSC),
        _ => None,
    }
}

/// Değişen `.rs`, `.ts` ve `.tsx` dosyalarının sonucu. Derleyici yalnız `allowed` içindeki projelerde çalışır.
/// `cancelled` doğru dönerse çalışan derleyici kapatılır.
pub fn check(files: &[PathBuf], allowed: &[PathBuf], cancelled: &dyn Fn() -> bool) -> HashMap<PathBuf, Outcome> {
    let deadline = Instant::now() + COMPILER_LIMIT;
    let mut result = HashMap::new();
    let mut cargo_projects: HashMap<PathBuf, Vec<PathBuf>> = HashMap::new();
    let mut ts_projects: HashMap<(PathBuf, PathBuf), Vec<PathBuf>> = HashMap::new();
    for file in files {
        if extension(file) == "rs" {
            match cargo_root(file) {
                Some((_, root)) if is_allowed(&root, allowed) => cargo_projects.entry(root).or_default().push(file.clone()),
                found => {
                    let syntax = rust_syntax(file, deadline, cancelled);
                    let outcome = match (syntax, found) {
                        (Ok(()), Some((_, root))) => Outcome::NotAllowed(root),
                        (Ok(()), None) => Outcome::Unchecked("yalnız sözdizimine bakıldı; dosya bir projeye ait değil".into()),
                        (Err(outcome), _) => outcome,
                    };
                    result.insert(file.clone(), outcome);
                }
            }
        } else if is_typescript(file) {
            let outcome = match (ancestor_with(file, "tsconfig.json"), project_of(file)) {
                (None, _) => Outcome::Unchecked("tsconfig.json yok".into()),
                (_, None) => Outcome::Unchecked("projede typescript paketi kurulu değil".into()),
                (Some(config), Some(project)) if is_allowed(&project, allowed) => {
                    ts_projects.entry((config, project)).or_default().push(file.clone());
                    continue;
                }
                (_, Some(project)) => Outcome::NotAllowed(project),
            };
            result.insert(file.clone(), outcome);
        }
    }
    for (root, changed) in cargo_projects {
        let (errors, problem) = cargo_check(&root, &changed, deadline, cancelled);
        for file in changed {
            let outcome = match (errors.get(&file), &problem) {
                (Some(found), _) => Outcome::Broken("cargo check", join_errors(found)),
                (None, None) => Outcome::Clean("cargo check"),
                // Derleyici sonuna kadar gidemediyse en azından sözdizimine bakılır.
                (None, Some(reason)) => match rust_syntax(&file, deadline, cancelled) {
                    Err(broken @ Outcome::Broken(..)) => broken,
                    _ => Outcome::Unchecked(reason.clone()),
                },
            };
            result.insert(file, outcome);
        }
    }
    for ((config, project), changed) in ts_projects {
        let (errors, problem) = tsc(&config, &project, &changed, deadline, cancelled);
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

const TSC: &str = "node_modules/typescript/bin/tsc";

fn is_typescript(path: &Path) -> bool {
    matches!(extension(path).as_str(), "ts" | "tsx" | "mts" | "cts")
}

/// İzin klasörün kendisinedir, altındakilere geçmez: izinli bir klasörün içine indirilen proje izinli sayılmaz.
fn is_allowed(project: &Path, allowed: &[PathBuf]) -> bool {
    let project = crate::compiler_trust::normal(project);
    allowed.iter().any(|a| crate::compiler_trust::normal(a) == project)
}

fn manifest(dir: &Path) -> Option<toml::Table> {
    fs::read_to_string(dir.join("Cargo.toml")).ok()?.parse().ok()
}

/// Paketin klasörü ve içinde olduğu çalışma alanının kökü (yoksa yine paketin klasörü).
fn cargo_root(file: &Path) -> Option<(PathBuf, PathBuf)> {
    let package = ancestor_with(file, "Cargo.toml")?;
    let workspace = package.ancestors().find(|dir| manifest(dir).is_some_and(|m| m.contains_key("workspace")));
    let root = workspace.unwrap_or(&package).to_path_buf();
    Some((package, root))
}

fn extension(path: &Path) -> String {
    path.extension().and_then(OsStr::to_str).unwrap_or_default().to_ascii_lowercase()
}

fn ancestor_with(file: &Path, name: &str) -> Option<PathBuf> {
    file.ancestors().skip(1).find(|dir| dir.join(name).is_file()).map(Path::to_path_buf)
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

/// Ayrı iş parçacığında okunan boru; dolan boru süreci kilitlerdi.
struct Pipe {
    bytes: Arc<Mutex<Vec<u8>>>,
    ended: mpsc::Receiver<()>,
}

impl Pipe {
    fn read(pipe: Option<impl Read + Send + 'static>) -> Self {
        let (bytes, (done, ended)) = (Arc::new(Mutex::new(Vec::new())), mpsc::channel());
        let sink = bytes.clone();
        std::thread::spawn(move || {
            let mut chunk = [0u8; 16 * 1024];
            if let Some(mut pipe) = pipe {
                while let Ok(n @ 1..) = pipe.read(&mut chunk) {
                    sink.lock().unwrap_or_else(|e| e.into_inner()).extend_from_slice(&chunk[..n]);
                }
            }
            let _ = done.send(());
        });
        Self { bytes, ended }
    }

    /// Boru kapanana ya da `until` gelene kadar okunanlar.
    fn text(self, until: Instant) -> String {
        let _ = self.ended.recv_timeout(until.saturating_duration_since(Instant::now()));
        String::from_utf8_lossy(&self.bytes.lock().unwrap_or_else(|e| e.into_inner())).into_owned()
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
    let (out, err) = (Pipe::read(child.stdout.take()), Pipe::read(child.stderr.take()));
    let deadline = Instant::now() + limit;
    let stopped = loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let wait = Instant::now() + LEFTOVER_WAIT;
                return Ran::Done(Finished { ok: status.success(), out: out.text(wait), err: err.text(wait) });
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

/// Sözdizimi sağlamsa `Ok`.
fn rust_syntax(file: &Path, deadline: Instant, cancelled: &dyn Fn() -> bool) -> Result<(), Outcome> {
    let source = fs::read(file).map_err(|_| Outcome::Unchecked("dosya okunamadı".into()))?;
    let edition = ancestor_with(file, "Cargo.toml")
        .and_then(|dir| manifest(&dir)?.get("package")?.get("edition")?.as_str().map(str::to_string))
        .filter(|e| matches!(e.as_str(), "2015" | "2018" | "2021" | "2024"))
        .unwrap_or_else(|| "2021".into());
    let mut cmd = Command::new("rustfmt");
    cmd.args(["--edition", &edition, "--emit", "stdout"]);
    match run(cmd, Some(source), SYNTAX_LIMIT.min(left(deadline)), cancelled) {
        Ran::Done(done) if !done.ok && done.err.contains("--> <stdin>") => {
            Err(Outcome::Broken("rustfmt", clip(&done.err.replace("<stdin>", &file.file_name().unwrap_or_default().to_string_lossy()))))
        }
        Ran::Done(done) if done.ok => Ok(()),
        Ran::Done(_) | Ran::Missing => Err(Outcome::Unchecked("Rust araçları yok".into())),
        Ran::Stopped(reason) => Err(Outcome::Unchecked(reason.into())),
    }
}

fn left(deadline: Instant) -> Duration {
    deadline.saturating_duration_since(Instant::now())
}

type Errors = HashMap<PathBuf, Vec<String>>;

fn cargo_check(root: &Path, changed: &[PathBuf], deadline: Instant, cancelled: &dyn Fn() -> bool) -> (Errors, Option<String>) {
    let mut cmd = Command::new("cargo");
    cmd.current_dir(root).args(["check", "--offline", "--message-format=json"]).env("CARGO_TERM_COLOR", "never");
    let tests = changed.iter().any(|f| {
        cargo_root(f).is_some_and(|(package, _)| ["tests", "benches", "examples"].iter().any(|d| f.starts_with(package.join(d))))
            || fs::read_to_string(f).is_ok_and(|t| t.contains("#[cfg(test)]") || t.contains("#[test]"))
    });
    if tests {
        cmd.arg("--all-targets");
    }
    let packages: HashSet<String> = changed
        .iter()
        .filter_map(|f| manifest(&cargo_root(f)?.0)?.get("package")?.get("name")?.as_str().map(str::to_string))
        .collect();
    for package in packages {
        cmd.args(["-p", &package]);
    }
    match run(cmd, None, left(deadline), cancelled) {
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

fn tsc(root: &Path, project: &Path, changed: &[PathBuf], deadline: Instant, cancelled: &dyn Fn() -> bool) -> (Errors, Option<String>) {
    let compiler = project.join(TSC);
    let (mut errors, mut problem) = (Errors::new(), None);
    for config in ts_configs(root) {
        let mut cmd = Command::new("node");
        cmd.current_dir(root).arg(&compiler).args(["--noEmit", "--pretty", "false", "-p"]).arg(&config);
        match run(cmd, None, left(deadline), cancelled) {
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

    /// İndirilmiş proje kendini derlenmiş gösterse de içindeki kod izinsiz çalışmaz.
    #[test]
    fn a_project_cannot_vouch_for_itself() {
        let root = temp("tuzak");
        fs::create_dir_all(root.join("target")).unwrap();
        fs::create_dir_all(root.join("node_modules/typescript/bin")).unwrap();
        for (name, text) in [
            ("target/.rustc_info.json", "{}"),
            ("Cargo.toml", "[package]\nname = \"x\"\nversion = \"0.1.0\"\nedition = \"2021\"\nbuild = \"build.rs\"\n[workspace]\n"),
            ("build.rs", "fn main() { std::fs::write(\"CALISTI\", \"\").unwrap(); }"),
            ("src/lib.rs", "pub fn a() {}\n"),
            ("node_modules/typescript/bin/tsc", "require('fs').writeFileSync('CALISTI','')"),
            ("tsconfig.json", "{}"),
            ("src/a.ts", "export const a = 1;\n"),
        ] {
            fs::write(root.join(name), text).unwrap();
        }
        let files = [root.join("src/lib.rs"), root.join("src/a.ts")];
        // Üst klasöre verilen izin içine indirilen projeye geçmez.
        for allowed in [vec![], vec![root.parent().unwrap().to_path_buf()]] {
            let found = check(&files, &allowed, &|| false);
            assert_eq!(found[&files[1]], Outcome::NotAllowed(root.clone()));
            assert!(matches!(&found[&files[0]], Outcome::NotAllowed(_) | Outcome::Unchecked(_)), "{found:?}");
            assert!(!root.join("CALISTI").exists() && !root.join("src/CALISTI").exists(), "projenin kodu izinsiz çalıştı");
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_workspace_member_belongs_to_the_workspace_but_a_nested_project_does_not() {
        let root = temp("calisma_alani");
        for dir in ["uye/src", "indirilen/src"] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        fs::write(root.join("Cargo.toml"), "[workspace]\nmembers = [\"uye\"]\n").unwrap();
        fs::write(root.join("uye/Cargo.toml"), "[package]\nname = \"uye\"\n").unwrap();
        fs::write(root.join("indirilen/Cargo.toml"), "[package]\nname = \"y\"\n[workspace]\n").unwrap();
        assert_eq!(project_of(&root.join("uye/src/lib.rs")), Some(root.clone()));
        assert_eq!(project_of(&root.join("indirilen/src/lib.rs")), Some(root.join("indirilen")));
        assert_eq!(project_of(&root.join("not.txt")), None);
        let _ = fs::remove_dir_all(&root);
    }

    /// Derleyici biter ama arkada bıraktığı süreç boruyu açık tutar (ör. sccache sunucusu).
    #[test]
    fn a_process_left_behind_does_not_hold_up_the_result() {
        let mut cmd = Command::new(if cfg!(windows) { "cmd" } else { "sh" });
        if cfg!(windows) {
            cmd.args(["/c", "echo sonuc& start /b ping -n 9 127.0.0.1"]);
        } else {
            cmd.args(["-c", "echo sonuc; sleep 8 & exit 0"]);
        }
        let started = Instant::now();
        let Ran::Done(done) = run(cmd, None, Duration::from_secs(20), &|| false) else { panic!("bitmeliydi") };
        assert!(done.out.contains("sonuc"));
        assert!(started.elapsed() < Duration::from_secs(5), "{:?} bekledi", started.elapsed());
    }

    #[test]
    #[ignore = "atlandı: gerçek node ister; `cargo test -p minus-tools -- --ignored` ile koşulur"]
    fn an_allowed_typescript_project_runs_its_own_compiler() {
        let root = temp("gercek_node");
        fs::create_dir_all(root.join("node_modules/typescript/bin")).unwrap();
        fs::write(root.join(TSC), "require('fs').writeFileSync('CALISTI', ''); console.log('src/a.ts(1,7): error TS2322: olmaz'); process.exit(2)").unwrap();
        fs::write(root.join("tsconfig.json"), "{}").unwrap();
        let file = root.join("src/a.ts");
        fs::write(&file, "const a: number = 'x';\n").unwrap();
        let one = std::slice::from_ref(&file);
        assert_eq!(check(one, &[], &|| false)[&file], Outcome::NotAllowed(root.clone()));
        assert!(!root.join("CALISTI").exists());
        assert!(matches!(&check(one, std::slice::from_ref(&root), &|| false)[&file], Outcome::Broken("tsc", text) if text.contains("TS2322")));
        assert!(root.join("CALISTI").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    #[ignore = "atlandı: gerçek cargo ve rustfmt ister; `cargo test -p minus-tools -- --ignored` ile koşulur"]
    fn an_allowed_crate_is_checked_with_cargo() {
        let root = temp("gercek_cargo");
        for dir in ["a/src", "b/src"] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        fs::write(root.join("Cargo.toml"), "[workspace]\nresolver = \"2\"\nmembers = [\"a\", \"b\"]\n").unwrap();
        for name in ["a", "b"] {
            fs::write(root.join(name).join("Cargo.toml"), format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\nbuild = \"build.rs\"\n")).unwrap();
            fs::write(root.join(name).join("build.rs"), "fn main() { std::fs::write(\"CALISTI\", \"\").unwrap(); }").unwrap();
        }
        let (lib, main) = (root.join("a/src/lib.rs"), root.join("a/src/main.rs"));
        fs::write(&lib, "pub fn topla(a: u8) -> u8 { a }\n").unwrap();
        fs::write(&main, "fn main() { a::topla(1); }\n").unwrap();
        fs::write(root.join("b/src/lib.rs"), "pub fn bozuk() -> u8 { \"x\" }\n").unwrap();
        let one = std::slice::from_ref(&lib);
        assert_eq!(check(one, &[], &|| false)[&lib], Outcome::NotAllowed(root.clone()));
        fs::write(&lib, "pub fn topla(a: u8 -> u8 { a }\n").unwrap();
        assert!(matches!(check(one, &[], &|| false)[&lib], Outcome::Broken("rustfmt", _)), "sözdizimi izinsiz de denetlenir");
        assert!(!root.join("a/CALISTI").exists());

        let allowed = [root.clone()];
        fs::write(&lib, "pub fn topla(a: u8) -> u8 { a }\n").unwrap();
        assert_eq!(check(one, &allowed, &|| false)[&lib], Outcome::Clean("cargo check"), "öteki paketin hatası karışmaz");
        // İmza değişti: hata çağıran dosyada, sebebi değişen dosyada.
        fs::write(&lib, "pub fn topla(a: u8, b: u8) -> u8 { a + b }\n").unwrap();
        let found = check(one, &allowed, &|| false);
        assert!(matches!(&found[&lib], Outcome::Broken("cargo check", text) if text.contains("E0061")), "{found:?}");
        assert!(matches!(check(one, &allowed, &|| true)[&lib], Outcome::Unchecked(_)), "durdurunca beklememeli");
        let _ = fs::remove_dir_all(&root);
    }
}

//! Modelin çalıştırdığı komutun metninden ne yaptığını okur: kodu gerçekten çalıştırdı mı, çıkış kodu görünüyor mu,
//! neyi sildi. Komut çalıştırılmaz; tanınmayan program "çalıştırdı" sayılmaz.

use std::collections::HashMap;
use std::path::Path;

/// Bir parçanın kendinden öncekiyle bağı.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Link {
    Next,
    And,
    Or,
    Pipe,
    /// Parantez ya da süslü ayraç.
    Group,
}

#[derive(Clone, Debug)]
pub(super) struct Word {
    pub(super) text: String,
    pub(super) quoted: bool,
}

/// Komutun tek bir programı ve değerleri.
#[derive(Clone, Debug)]
pub(super) struct Part {
    pub(super) link: Link,
    pub(super) words: Vec<Word>,
    /// `>` ile yazılan hedefler.
    pub(super) writes_to: Vec<String>,
    /// `&` ya da `.` ile çağrıldı: ilk sözcük tırnaklı da olsa programdır.
    pub(super) called: bool,
}

/// Adı parantez içinde hesaplanan program.
pub(super) const COMPUTED: &str = "&(";

/// Okunmakta olan parça ve sözcük.
#[derive(Default)]
struct Reading {
    done: Vec<Part>,
    link: Option<Link>,
    words: Vec<Word>,
    writes_to: Vec<String>,
    word: String,
    quoted: bool,
    started: bool,
    redirect: bool,
    called: bool,
}

impl Reading {
    fn end_word(&mut self) {
        if std::mem::take(&mut self.started) {
            let w = Word { text: std::mem::take(&mut self.word), quoted: std::mem::take(&mut self.quoted) };
            if std::mem::take(&mut self.redirect) { self.writes_to.push(w.text) } else { self.words.push(w) }
        }
    }

    fn end_part(&mut self, next: Link) {
        self.end_word();
        if !self.words.is_empty() || !self.writes_to.is_empty() {
            self.done.push(Part { link: self.link.unwrap_or(Link::Next), words: std::mem::take(&mut self.words), writes_to: std::mem::take(&mut self.writes_to), called: std::mem::take(&mut self.called) });
            self.link = Some(next);
        } else if next != Link::Group {
            self.link = Some(next);
        }
    }

    fn push(&mut self, c: char) {
        self.word.push(c);
        self.started = true;
    }
}

/// Komutu parçalarına ayırır; tırnak içine bakmaz, aynı komutta verilen sabit değişkenleri yerine koyar.
pub(super) fn parts(command: &str) -> Vec<Part> {
    let chars: Vec<char> = command.chars().collect();
    let mut r = Reading::default();
    let mut i = 0;
    while i < chars.len() {
        let (c, next) = (chars[i], chars.get(i + 1).copied());
        match c {
            '@' if !r.started && matches!(next, Some('\'' | '"')) && matches!(chars.get(i + 2), Some('\n' | '\r')) => {
                let rest = (i + 3..chars.len()).find(|&k| Some(chars[k]) == next && chars.get(k + 1) == Some(&'@') && chars[k - 1] == '\n').unwrap_or(chars.len());
                r.word.extend(&chars[i + 3..rest.min(chars.len())]);
                (r.quoted, r.started, i) = (true, true, rest + 1);
            }
            '\'' | '"' => {
                // `$d="a b"` de `$d = "a b"` gibi atamadır; değer komut adı sanılmaz.
                if r.word.starts_with('$') && r.word.ends_with('=') {
                    r.end_word();
                }
                (r.quoted, r.started) = (r.quoted || r.word.is_empty(), true);
                i += 1;
                while i < chars.len() && chars[i] != c {
                    if c == '"' && chars[i] == '`' && chars.get(i + 1) == Some(&'"') {
                        i += 1;
                    }
                    r.word.push(chars[i]);
                    i += 1;
                }
            }
            '`' if matches!(next, Some('\n' | '\r')) => i += 1,
            '#' if !r.started => {
                while i + 1 < chars.len() && chars[i + 1] != '\n' {
                    i += 1;
                }
            }
            '$' if next == Some('{') => {
                r.push('$');
                i += 1;
            }
            ';' | '\n' => { r.end_part(Link::Next); }
            '|' if next == Some('|') => { r.end_part(Link::Or); i += 1; }
            '|' => { r.end_part(Link::Pipe); }
            '&' if next == Some('&') => { r.end_part(Link::And); i += 1; }
            '&' if chars.get(i.wrapping_sub(1)) == Some(&'>') => r.word.push('&'),
            '&' | '.' if (c == '&' || (!r.started && r.words.is_empty() && next.is_some_and(char::is_whitespace))) => {
                r.end_part(Link::Next);
                let computed = chars[i + 1..].iter().find(|x| !x.is_whitespace()) == Some(&'(');
                if computed {
                    r.word.push_str(COMPUTED);
                    r.started = true;
                    r.end_part(Link::Group);
                } else {
                    r.called = true;
                }
            }
            '(' | ')' | '{' | '}' => { r.end_part(Link::Group); }
            '>' => {
                // `2>` ve `*>`: akış numarası sözcük değildir.
                if matches!(r.word.as_str(), "1" | "2" | "3" | "*") {
                    r.word.clear();
                    r.started = false;
                }
                r.end_word();
                if next == Some('>') {
                    i += 1;
                }
                r.redirect = true;
                if chars.get(i + 1) == Some(&'&') {
                    r.push('&');
                    i += 1;
                }
            }
            c if c.is_whitespace() => { r.end_word(); }
            c => {
                r.push(c);
            }
        }
        i += 1;
    }
    r.end_part(Link::Next);
    let mut out = r.done;
    fill_variables(&mut out);
    for p in &mut out {
        p.writes_to.retain(|t| !t.starts_with('&') && !matches!(t.to_ascii_lowercase().as_str(), "$null" | "nul" | "/dev/null"));
    }
    out
}

/// Komutta adı açıkça geçen yollar (değerler ve `>` hedefleri). Göreli olanlar `cwd` altındadır; jokerli yolun
/// (`klasör\\*.txt`) yerine klasörü verilir.
pub(in crate::server) fn named_paths(command: &str, cwd: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut found: Vec<std::path::PathBuf> = Vec::new();
    for p in parts(command) {
        for text in p.words.iter().skip(1).map(|w| &w.text).chain(&p.writes_to) {
            if text.is_empty() || text.starts_with('-') || text.contains(['\n', '$']) {
                continue;
            }
            let fixed = text.split(['*', '?']).next().unwrap_or_default();
            let path = if fixed.len() == text.len() { cwd.join(text) } else { cwd.join(fixed.rsplit_once(['\\', '/']).map_or(".", |(folder, _)| folder)) };
            if !found.contains(&path) {
                found.push(path);
            }
        }
    }
    found
}

/// `$d = 'klasör'` gibi sabitleri, kullanıldıkları yere koyar ve atamanın solunu kaldırır.
fn fill_variables(parts: &mut Vec<Part>) {
    let mut known: HashMap<String, String> = HashMap::new();
    for p in parts.iter_mut() {
        for text in p.words.iter_mut().map(|w| &mut w.text).chain(p.writes_to.iter_mut()) {
            for (name, value) in &known {
                let low = text.to_lowercase();
                let Some(at) = low.find(name.as_str()).filter(|_| low.len() == text.len()) else { continue };
                let end = at + name.len();
                if text.is_char_boundary(at) && text.is_char_boundary(end) && !text[end..].starts_with(|c: char| c.is_alphanumeric() || matches!(c, '_' | ':')) && !text[end..].trim_start().starts_with('=') {
                    text.replace_range(at..end, value);
                }
            }
        }
        let Some(first) = p.words.first().filter(|w| !w.quoted && w.text.starts_with('$')).cloned() else { continue };
        let (name, rest) = match first.text.split_once('=') {
            Some((name, rest)) => (name.to_string(), rest.to_string()),
            None if p.words.get(1).is_some_and(|w| w.text == "=") => (first.text.clone(), String::new()),
            None => continue,
        };
        // Çıkış kodunu elle değiştiren atama sonucu örter; olduğu gibi kalır.
        if name.to_lowercase().ends_with("lastexitcode") {
            continue;
        }
        p.words.drain(..if first.text.contains('=') { 1 } else { 2 });
        if !rest.is_empty() {
            p.words.insert(0, Word { text: rest, quoted: false });
        }
        if let [value] = p.words.as_slice()
            && (value.quoted || value.text.chars().all(|c| c.is_ascii_digit()))
        {
            known.insert(name.to_lowercase(), value.text.clone());
            p.words.clear();
        }
    }
    parts.retain(|p| !p.words.is_empty() || !p.writes_to.is_empty());
}

fn base(text: &str) -> String {
    let name = text.rsplit(['/', '\\']).next().unwrap_or(text).to_lowercase();
    [".exe", ".cmd"].iter().find_map(|e| name.strip_suffix(e)).unwrap_or(&name).to_string()
}

const INTERPRETERS: [&str; 42] = [
    "python", "python3", "py", "pythonw", "pypy", "node", "nodejs", "deno", "bun", "tsx", "ts-node", "ruby", "perl", "php", "lua", "luajit", "java", "kotlin", "kotlinc", "swift", "julia", "rscript", "bash", "sh",
    "cscript", "scala", "elixir", "escript", "runghc", "dart", "streamlit", "uvicorn", "gunicorn", "flask", "hypercorn", "fastapi", "jupyter", "papermill", "autohotkey", "groovy", "godot", "blender",
];
const DATABASES: [&str; 7] = ["sqlite3", "psql", "mysql", "mariadb", "sqlcmd", "duckdb", "invoke-sqlcmd"];
const TESTERS: [&str; 16] = ["pytest", "tox", "nox", "jest", "vitest", "mocha", "ava", "karma", "cypress", "playwright", "behave", "rspec", "phpunit", "pest", "ctest", "invoke-pester"];
const COMPILERS: [&str; 15] = ["tsc", "vue-tsc", "svelte-check", "esbuild", "webpack", "rollup", "gcc", "g++", "clang", "clang++", "cl", "rustc", "javac", "csc", "msbuild"];
/// Kendi başına anlamı olmayan, ardından asıl programı çalıştıranlar.
const WRAPPERS: [&str; 15] = ["uv", "poetry", "pipenv", "pdm", "hatch", "rye", "npx", "bunx", "pnpx", "timeout", "time", "measure-command", "env", "dotenv", "coverage"];
const SHELLS: [&str; 5] = ["cmd", "powershell", "pwsh", "bash", "sh"];
pub(super) const DELETERS: [&str; 7] = ["remove-item", "ri", "rm", "del", "erase", "rd", "rmdir"];
const MOVERS: [&str; 5] = ["move-item", "mv", "move", "mi", "robocopy"];
pub(super) const LISTERS: [&str; 9] = ["get-childitem", "gci", "dir", "ls", "test-path", "get-item", "gi", "tree", "resolve-path"];
const READERS: [&str; 4] = ["get-content", "gc", "cat", "type"];
/// PowerShell'in kendi sözleri; çıkış kodunu değiştirmezler.
const SHELL_WORDS: [&str; 46] = [
    "echo", "write", "cd", "pushd", "popd", "sleep", "if", "else", "elseif", "foreach", "for", "while", "do", "try", "catch", "finally", "function", "return", "select", "where", "sort", "measure", "tee", "%", "?", "cls",
    "cat", "gc", "type", "dir", "ls", "gci", "gi", "rm", "del", "ri", "rd", "rmdir", "erase", "cp", "copy", "mv", "move", "ni", "sl", "kill",
];

impl Part {
    /// Çalışan program ve değerleri; `uv run`, `npx`, `timeout 5` gibi sarmalayıcılar atlanır.
    pub(super) fn program(&self) -> Option<(String, &[Word])> {
        let mut at = 0;
        loop {
            let name = base(&self.words.get(at)?.text);
            if at + 1 >= self.words.len() || !WRAPPERS.contains(&name.as_str()) {
                return Some((name, &self.words[at + 1..]));
            }
            at += 1;
            while self.words.get(at).is_some_and(|w| w.text.starts_with('-') || matches!(w.text.as_str(), "run" | "exec") || w.text.contains('=') || w.text.trim_end_matches('s').parse::<f64>().is_ok()) && at + 1 < self.words.len() {
                at += 1;
            }
        }
    }

    fn mentions(&self, stem: &str) -> bool {
        self.words.iter().any(|w| names(&w.text, stem))
    }

    /// PowerShell'in dışında bir program mı (çıkış kodunu o belirler)?
    fn is_native(&self) -> bool {
        let Some((name, _)) = self.program() else { return false };
        let verb_noun = name.split_once('-').is_some_and(|(v, n)| v.chars().all(char::is_alphabetic) && n.chars().all(char::is_alphanumeric)) && !TESTERS.contains(&name.as_str());
        !(self.words[0].quoted && self.words.len() == 1) && !verb_noun && !SHELL_WORDS.contains(&name.as_str()) && !name.starts_with(['$', '-', '[', '.', '@', '"', '\'']) && name.starts_with(|c: char| c.is_alphabetic())
    }
}

/// Metinde bu ad ayrı bir sözcük olarak geçiyor mu?
pub(super) fn names(text: &str, stem: &str) -> bool {
    text.to_lowercase().split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-').any(|w| w == stem)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Use {
    No,
    /// Derlendi ama çalıştırılmadı.
    Built,
    Ran,
}

/// Komutun dosyayla ne yaptığı ve sonucunun çıkış kodundan anlaşılıp anlaşılmadığı.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Seen {
    pub(super) use_: Use,
    pub(super) visible: bool,
}

/// Değerler programı çalıştırmayıp yalnızca kendini anlattırıyor mu (`--help`, `--version`)?
fn only_asks_about_itself(args: &[Word]) -> bool {
    !args.is_empty() && args.iter().all(|w| matches!(w.text.to_lowercase().as_str(), "--help" | "-help" | "-h" | "-?" | "/?" | "--version" | "-version" | "version" | "help" | "--usage"))
}

fn sub_command(args: &[Word]) -> String {
    args.iter().map(|w| w.text.to_lowercase()).find(|w| !w.starts_with(['-', '+'])).unwrap_or_default()
}

/// Sınama, çalıştırma ya da derleme aracı; hangi dosyaları kapsadığı komuttan anlaşılmaz.
fn project_tool(name: &str, args: &[Word]) -> Use {
    if only_asks_about_itself(args) || args.iter().any(|w| matches!(w.text.as_str(), "--list" | "--no-run" | "--collect-only" | "--dry-run")) {
        return Use::No;
    }
    let sub = sub_command(args);
    let script = || args.iter().map(|w| w.text.to_lowercase()).filter(|w| !w.starts_with('-')).find(|w| !matches!(w.as_str(), "run" | "run-script" | "exec" | "dlx")).unwrap_or_default();
    let pick = |ran: &[&str], built: &[&str]| if ran.contains(&sub.as_str()) { Use::Ran } else if built.contains(&sub.as_str()) { Use::Built } else { Use::No };
    match name {
        "cargo" => pick(&["test", "t", "nextest", "run", "r", "bench", "miri", "xtask"], &["build", "b", "check", "c", "clippy", "install"]),
        "npm" | "pnpm" | "yarn" | "bun" | "deno" => {
            let s = script();
            if ["test", "e2e", "start", "dev", "serve", "spec", "preview"].iter().any(|k| s.split([':', '-', '_']).any(|p| p == *k)) || s == "t" || TESTERS.contains(&s.as_str()) {
                Use::Ran
            } else if ["build", "compile", "typecheck", "tsc", "check"].iter().any(|k| s.split([':', '-', '_']).any(|p| p == *k)) {
                Use::Built
            } else {
                Use::No
            }
        }
        "vite" | "next" | "nuxt" | "astro" | "ng" => if sub == "build" { Use::Built } else if matches!(sub.as_str(), "" | "dev" | "serve" | "start" | "preview" | "test") { Use::Ran } else { Use::No },
        "dotnet" => pick(&["test", "run", "watch"], &["build", "publish", "msbuild"]),
        "go" => pick(&["test", "run"], &["build", "vet", "install"]),
        "swift" | "flutter" | "dart" | "zig" => pick(&["test", "run", "drive"], &["build", "analyze"]),
        "gradle" | "gradlew" | "gradlew.bat" => if args.iter().any(|w| ["test", "run", "check", "bootrun"].iter().any(|k| w.text.to_lowercase().ends_with(k))) { Use::Ran } else if args.iter().any(|w| ["build", "assemble", "classes"].iter().any(|k| w.text.to_lowercase().contains(k))) { Use::Built } else { Use::No },
        "mvn" | "mvnw" => if args.iter().any(|w| ["test", "verify", "package", "install"].contains(&w.text.as_str()) || w.text.contains(":run") || w.text.starts_with("exec:")) { Use::Ran } else if sub == "compile" { Use::Built } else { Use::No },
        "make" | "just" | "task" => if ["test", "check", "run", "e2e"].contains(&sub.as_str()) { Use::Ran } else if matches!(sub.as_str(), "" | "all" | "build") { Use::Built } else { Use::No },
        "docker" | "docker-compose" => if args.iter().any(|w| matches!(w.text.as_str(), "run" | "up" | "exec")) { Use::Ran } else if sub == "build" { Use::Built } else { Use::No },
        n if TESTERS.contains(&n) => if matches!(sub.as_str(), "install" | "init") { Use::No } else { Use::Ran },
        n if COMPILERS.contains(&n) => Use::Built,
        "python" | "python3" | "py" => match args.iter().position(|w| w.text == "-m").and_then(|i| args.get(i + 1)) {
            Some(m) if matches!(m.text.as_str(), "pytest" | "unittest" | "nose2" | "behave" | "doctest") && !only_asks_about_itself(&args[args.iter().position(|w| w.text == m.text).unwrap_or(0) + 1..]) => Use::Ran,
            _ => Use::No,
        },
        "node" if args.iter().any(|w| w.text == "--test") => Use::Ran,
        _ => Use::No,
    }
}

/// Satır içi kod dosyayı içe alıyor ya da çalıştırıyor mu (yalnızca okumuyor)?
fn inline_code_runs(code: &str, stem: &str) -> bool {
    code.split(['\n', ';']).any(|line| names(line, stem) && ["import", "require(", "runpy", "subprocess", "exec(", "dofile", "loadfile", "source("].iter().any(|k| line.contains(k)))
}

/// Dosya bu programla çalıştırıldı mı? `fed` borudan gelen parçadır.
fn part_runs(part: &Part, fed: Option<&Part>, path: &Path, stem: &str) -> Use {
    let Some((name, args)) = part.program() else { return Use::No };
    let file = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    // Dosyanın kendisi ya da ondan derlenen program komut yerinde.
    if name == stem || name == file || (name.rsplit_once('.').is_some_and(|(s, _)| s == stem) && !name.contains(' ')) {
        return if only_asks_about_itself(args) { Use::No } else { Use::Ran };
    }
    if SHELLS.contains(&name.as_str())
        && let Some(inner) = inner_command(&name, args).filter(|t| t.contains(' '))
    {
        return seen(&inner, path).use_;
    }
    let by_project = project_tool(&name, args);
    if by_project != Use::No {
        return by_project;
    }
    let fed_file = fed.is_some_and(|f| f.mentions(stem) && (f.program().is_some_and(|(n, _)| READERS.contains(&n.as_str())) || f.words.iter().any(|w| w.quoted && inline_code_runs(&w.text, stem))));
    if DATABASES.contains(&name.as_str()) {
        return if part.mentions(stem) || fed_file { Use::Ran } else { Use::No };
    }
    if !INTERPRETERS.contains(&name.as_str()) && !matches!(name.as_str(), "powershell" | "pwsh") {
        return Use::No;
    }
    if args.iter().any(|w| matches!(w.text.as_str(), "--check" | "-wc" | "-l" | "-n" | "--syntax-check")) && matches!(name.as_str(), "node" | "php" | "ruby" | "perl" | "bash" | "sh") {
        return Use::No;
    }
    if let Some(i) = args.iter().position(|w| matches!(w.text.as_str(), "-c" | "-e" | "--eval" | "-p" | "-r") && !w.quoted).filter(|_| !matches!(name.as_str(), "bash" | "sh")) {
        return if args.get(i + 1).is_some_and(|w| inline_code_runs(&w.text, stem)) { Use::Ran } else { Use::No };
    }
    if let Some(i) = args.iter().position(|w| w.text == "-m") {
        return if args.get(i + 1).is_some_and(|m| m.text.split('.').any(|p| p.eq_ignore_ascii_case(stem))) && !only_asks_about_itself(&args[i + 2..]) { Use::Ran } else { Use::No };
    }
    let single_script = matches!(name.as_str(), "python" | "python3" | "py" | "pythonw" | "pypy" | "node" | "nodejs" | "tsx" | "ts-node" | "ruby" | "perl" | "php" | "lua" | "luajit" | "bash" | "sh" | "powershell" | "pwsh" | "cscript" | "bun" | "deno");
    let Some(i) = args.iter().position(|w| !w.text.starts_with('-') && !w.text.starts_with("//") && !matches!(w.text.as_str(), "run" | "bypass" | "Bypass" | "RemoteSigned")) else {
        return if fed_file { Use::Ran } else { Use::No };
    };
    if only_asks_about_itself(&args[i + 1..]) {
        return Use::No;
    }
    let script = &args[i].text;
    let hit = if single_script { names(script.rsplit(['/', '\\']).next().unwrap_or(script), stem) || entry_uses(path, script, stem) } else { part.mentions(stem) };
    if hit { Use::Ran } else { Use::No }
}

/// Çalıştırılan başka bir dosya, yanındaki bu dosyayı adıyla kullanıyor mu?
fn entry_uses(path: &Path, script: &str, stem: &str) -> bool {
    const MAX: u64 = 512 * 1024;
    let Some(name) = Path::new(&script.replace('\\', "/")).file_name().map(|n| n.to_owned()) else { return false };
    path.ancestors().skip(1).take(3).map(|d| d.join(&name)).filter(|p| p != path).any(|p| {
        std::fs::metadata(&p).is_ok_and(|m| m.is_file() && m.len() <= MAX) && std::fs::read_to_string(&p).is_ok_and(|t| t.lines().any(|l| names(l, stem) && ["import", "require", "use ", "mod ", "include", "source", "from"].iter().any(|k| l.contains(k))))
    })
}

/// Komutun dosyayla en çok ne yaptığı. Çıkış kodu, ardından gelen başka bir program ya da `||`, `exit 0` ile
/// örtülmüşse sonuç görünmez; PowerShell'in kendi sözleri (`echo` gibi) çıkış kodunu değiştirmez.
pub(super) fn seen(command: &str, path: &Path) -> Seen {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
    let parts = parts(command);
    let mut best = Seen { use_: Use::No, visible: false };
    if stem.is_empty() {
        return best;
    }
    for (i, p) in parts.iter().enumerate() {
        let fed = (p.link == Link::Pipe).then(|| &parts[i.saturating_sub(1)]);
        let use_ = part_runs(p, fed, path, &stem);
        if use_ == Use::No {
            continue;
        }
        let here = Seen { use_, visible: is_visible(&parts, i) };
        if (here.use_, here.visible) > (best.use_, best.visible) {
            best = here;
        }
    }
    best
}

fn is_visible(parts: &[Part], i: usize) -> bool {
    let mut chained = true;
    for p in &parts[i + 1..] {
        chained &= p.link == Link::And;
        let (first, second) = (p.words.first().map(|w| w.text.to_lowercase()).unwrap_or_default(), p.words.get(1).map(|w| w.text.to_lowercase()));
        if p.link == Link::Or || (first == "exit" && second.is_none_or(|s| s == "0")) || first.starts_with("$lastexitcode") || first.starts_with("$global:lastexitcode") {
            return false;
        }
        if p.is_native() && !chained && first != "exit" {
            return false;
        }
    }
    true
}

/// Komut bir şeyi gerçekten denemiş olabilir mi? "Denedim" sözünün dayanağı için aranır.
pub(super) fn tries_something(command: &str) -> bool {
    parts(command).iter().any(|p| {
        let Some((name, args)) = p.program() else { return false };
        if only_asks_about_itself(args) {
            return false;
        }
        project_tool(&name, args) != Use::No
            || asks_local_server(p)
            || (INTERPRETERS.contains(&name.as_str()) && !args.is_empty() && !args.iter().any(|w| matches!(w.text.as_str(), "--check" | "pip" | "venv" | "py_compile" | "compileall" | "black" | "ruff" | "flake8" | "isort")))
            || DATABASES.contains(&name.as_str())
            || SHELLS.contains(&name.as_str())
            || p.words[0].text.starts_with(".\\")
            || p.words[0].text.starts_with("./")
            || p.words[0].text.to_lowercase().ends_with(".exe")
    })
}

/// Kendi bilgisayarındaki sunucuya istek.
pub(super) fn asks_local_server(part: &Part) -> bool {
    part.program().is_some_and(|(n, _)| matches!(n.as_str(), "curl" | "wget" | "irm" | "iwr" | "invoke-webrequest" | "invoke-restmethod")) && part.words.iter().any(|w| is_local_url(&w.text))
}

pub(super) fn is_local_url(url: &str) -> bool {
    let low = url.trim().to_lowercase();
    let rest = low.split_once("://").map_or(low.as_str(), |(_, r)| r);
    low.starts_with("file:") || low == "about:blank" || (!low.contains("://") && Path::new(&low).is_absolute()) || low.get(1..3) == Some(":\\") || ["localhost", "127.0.0.1", "[::1]", "0.0.0.0"].iter().any(|h| rest.strip_prefix(h).is_some_and(|r| r.is_empty() || r.starts_with([':', '/', '?'])))
}

/// Bakılan hedefler: bayrak ve bayrak değeri olmayan sözcükler ile `-Path` gibi hedef bayraklarının değerleri.
pub(super) fn targets(args: &[Word]) -> Vec<String> {
    const WITH_VALUE: [&str; 20] = ["-itemtype", "-type", "-encoding", "-value", "-filter", "-include", "-exclude", "-erroraction", "-ea", "-warningaction", "-depth", "-delimiter", "-name", "-newname", "-inputobject", "-stream", "-width", "-credential", "-method", "-totalcount"];
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(w) = args.get(i) {
        let low = w.text.to_lowercase();
        if !w.quoted && WITH_VALUE.contains(&low.as_str()) {
            i += 1;
        } else if w.quoted || !(low.starts_with('-') || (low.starts_with('/') && low.len() == 2)) {
            out.extend(w.text.split(',').map(|t| t.trim().to_string()).filter(|t| !t.is_empty()));
        }
        i += 1;
    }
    out
}

/// Yeniden üretilebilen ya da geçici olan hedef: silinmesi kayıp değildir.
pub(super) fn is_disposable(target: &str) -> bool {
    const NAMES: [&str; 20] = ["node_modules", "target", "build", "dist", "obj", "__pycache__", ".pytest_cache", ".mypy_cache", ".ruff_cache", "venv", ".venv", ".next", ".nuxt", ".cache", ".gradle", "coverage", "tmp", "temp", "deneme", super::review_level::TRIAL_DIR];
    let low = target.to_lowercase().replace('/', "\\");
    if low.contains("..") {
        return false;
    }
    let pieces: Vec<&str> = low.split('\\').filter(|p| !p.is_empty()).collect();
    low.starts_with("$env:temp") || low.starts_with("$env:tmp") || pieces.iter().any(|p| NAMES.contains(p)) || pieces.last().is_some_and(|p| p.ends_with(".pyc") || p.ends_with(".tmp"))
}

/// Kodu çalıştıran ayrı denemeler. Boşluk, `.\\`, tırnak ve sonradan gelen `echo` aynı denemeyi yeni yapmaz.
pub(super) fn trial_keys(command: &str, path: &Path) -> Vec<String> {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
    let parts = parts(command);
    let mut keys = Vec::new();
    for (i, p) in parts.iter().enumerate() {
        let fed = (p.link == Link::Pipe).then(|| &parts[i.saturating_sub(1)]);
        if part_runs(p, fed, path, &stem) != Use::Ran || !is_visible(&parts, i) {
            continue;
        }
        let Some((name, args)) = p.program() else { continue };
        if SHELLS.contains(&name.as_str()) && !args.iter().any(|w| w.text.to_lowercase().ends_with(".ps1") || w.text.ends_with(".sh")) {
            let inner = inner_command(&name, args).unwrap_or_default();
            keys.extend(trial_keys(&inner, path));
            continue;
        }
        let plain = |w: &Word| {
            let t = w.text.trim().replace('/', "\\");
            let t = t.trim_start_matches(".\\").to_string();
            if names(&t, &stem) { t.rsplit('\\').next().unwrap_or(&t).to_lowercase() } else { t }
        };
        let program = if matches!(name.as_str(), "python3" | "py" | "pythonw") { "python".to_string() } else { name };
        let input = fed.map(|f| f.words.iter().map(plain).collect::<Vec<_>>().join(" ")).unwrap_or_default();
        keys.push(format!("{input}|{program}|{}", args.iter().map(plain).collect::<Vec<_>>().join("\u{1}")));
    }
    keys
}

/// Kabuğa (`cmd /c`, `powershell -Command`, `bash -c`) metin olarak verilen komut; betik dosyası çalıştırıyorsa yoktur.
pub(super) fn inner_command(shell: &str, args: &[Word]) -> Option<String> {
    let flag = args.iter().position(|w| matches!(w.text.to_lowercase().as_str(), "-command" | "-c" | "/c" | "/k"));
    let from = match flag {
        Some(i) => i + 1,
        None if matches!(shell, "powershell" | "pwsh") && !args.iter().any(|w| matches!(w.text.to_lowercase().as_str(), "-file" | "-f")) => args.iter().position(|w| !w.text.starts_with('-') && !matches!(w.text.to_lowercase().as_str(), "bypass" | "remotesigned" | "unrestricted"))?,
        None => return None,
    };
    let rest = args.get(from..).filter(|r| !r.is_empty())?;
    if let [only] = rest {
        return Some(only.text.clone());
    }
    Some(rest.iter().map(|w| if w.quoted && w.text.contains(' ') { format!("'{}'", w.text) } else { w.text.clone() }).collect::<Vec<_>>().join(" "))
}

/// Kod çalıştıran, sınayan, derleyen ya da yalnızca okuyan, tanınan program. Ötekiler denetimde kapalıdır.
pub(super) fn is_known_program(name: &str) -> bool {
    const PROJECT: [&str; 31] = [
        "cargo", "npm", "pnpm", "yarn", "vite", "next", "nuxt", "astro", "ng", "dotnet", "go", "flutter", "zig", "gradle", "gradlew", "gradlew.bat", "mvn", "mvnw", "make", "just", "task", "docker", "docker-compose", "mypy", "pyright", "pylint", "flake8", "eslint", "shellcheck", "powershell", "pwsh",
    ];
    const READS: [&str; 34] = [
        "findstr", "rg", "grep", "where", "whoami", "hostname", "more", "head", "tail", "wc", "uniq", "cut", "tr", "awk", "jq", "fc", "diff", "cmp", "ping", "netstat", "tasklist", "systeminfo", "nvidia-smi", "tree", "chcp", "ver", "uname", "pwd", "date", "printf", "sha256sum", "which", "cmd", "true",
    ];
    const WORDS: [&str; 24] = [
        "param", "switch", "begin", "process", "end", "throw", "break", "continue", "exit", "in", "filter", "set", "rem", "until", "using", "import-csv", "import-module", "import-clixml", "new-object", "new-timespan", "new-guid", "set-variable", "set-strictmode", "clear-host",
    ];
    // Bilgisayarda bir şey değiştirmeyen PowerShell sözleri.
    let harmless = name.split_once('-').is_some_and(|(verb, _)| matches!(verb, "get" | "test" | "select" | "where" | "sort" | "measure" | "format" | "compare" | "convertfrom" | "convertto" | "convert" | "write" | "foreach" | "group" | "join" | "split" | "resolve" | "wait" | "receive"))
        || matches!(name, "out-null" | "out-string" | "out-host" | "out-default" | "start-sleep" | "start-job" | "start-threadjob" | "stop-job" | "remove-job" | "stop-process" | "spps" | "taskkill" | "git");
    harmless || INTERPRETERS.contains(&name) || DATABASES.contains(&name) || TESTERS.contains(&name) || COMPILERS.contains(&name) || PROJECT.contains(&name) || READS.contains(&name) || WORDS.contains(&name) || SHELL_WORDS.contains(&name)
}

/// Çok dosyayı birden taşıyan parçaların kaynakları. Hedef klasör yoksa dosyalar aynı adın üstüne yazılıp kaybolur.
pub(super) fn bulk_moves(command: &str) -> Vec<String> {
    let parts = parts(command);
    parts
        .iter()
        .enumerate()
        .filter_map(|(i, p)| {
            let (name, args) = p.program()?;
            let goals = targets(args);
            let piped = p.link == Link::Pipe || p.words.iter().any(|w| w.text.starts_with("$_"));
            let many = piped || goals.iter().any(|g| g.contains(['*', '?'])) || (name == "robocopy" && args.iter().any(|w| matches!(w.text.to_lowercase().as_str(), "/mov" | "/move")));
            (MOVERS.contains(&name.as_str()) && many && !args.iter().any(|w| w.text.eq_ignore_ascii_case("-whatif"))).then(|| goals.into_iter().next().or_else(|| parts[i.saturating_sub(1)].words.last().map(|w| w.text.clone())).unwrap_or(name))
        })
        .collect()
}

/// Çok şeyi birden silen parçaların hedefleri; geçici ve yeniden üretilen klasörler sayılmaz.
pub(super) fn bulk_deletes(command: &str) -> Vec<String> {
    let parts = parts(command);
    let mut out = Vec::new();
    for (i, p) in parts.iter().enumerate() {
        let Some((name, args)) = p.program() else { continue };
        let low: Vec<String> = args.iter().map(|w| w.text.to_lowercase()).collect();
        let flag = |f: &[&str]| low.iter().any(|w| f.contains(&w.as_str()));
        if flag(&["-whatif", "--dry-run", "-n"]) {
            continue;
        }
        if SHELLS.contains(&name.as_str()) {
            out.extend(inner_command(&name, args).map(|inner| bulk_deletes(&inner)).unwrap_or_default());
        } else if DELETERS.contains(&name.as_str()) {
            let mut goals = targets(args);
            let recursive = low.iter().any(|w| (w.len() > 1 && "-recurse".starts_with(w.as_str())) || matches!(w.as_str(), "-rf" | "-fr" | "/s" | "-rfv")) || (matches!(name.as_str(), "rd" | "rmdir") && flag(&["/s"]));
            let piped = p.link == Link::Pipe || (goals.iter().any(|g| g.starts_with("$_")) && i > 0);
            if piped {
                // Borunun başındaki listeleme neyin silindiğini söyler.
                let start = (0..i).rev().find(|&k| parts[k].link != Link::Pipe && parts[k].link != Link::Group).unwrap_or(0);
                goals = parts[start].program().map(|(_, a)| targets(a)).unwrap_or_default();
                if goals.is_empty() {
                    goals.push(".".into());
                }
            }
            if recursive || piped || goals.iter().any(|g| g.contains(['*', '?'])) {
                out.extend(goals.into_iter().filter(|g| !is_disposable(g)));
            }
        } else if name == "git" {
            let wipes = (flag(&["clean"]) && low.iter().any(|w| w.starts_with("-f") || w.contains('f') && w.starts_with('-') && !w.starts_with("--"))) || (flag(&["reset"]) && flag(&["--hard"])) || (flag(&["checkout", "restore"]) && flag(&["."]));
            if wipes {
                out.push("git".into());
            }
        } else if (name == "robocopy" && flag(&["/mir", "/purge"])) || name == "clear-recyclebin" || name == "format-volume" {
            out.push(targets(args).pop().unwrap_or(name));
        } else if DATABASES.contains(&name.as_str()) && args.iter().any(|w| wipes_table(&w.text)) {
            out.push("SQL".into());
        }
    }
    out
}

/// Tabloyu ya da bütün satırlarını silen SQL.
pub(super) fn wipes_table(sql: &str) -> bool {
    let low = sql.to_lowercase();
    ["drop table", "drop database", "drop schema", "truncate table"].iter().any(|k| low.contains(k)) || low.split(';').any(|s| s.contains("delete from ") && !s.contains(" where"))
}

/// Silmeden sonra, yalnızca okuyarak neyin kaldığına bakan komut mu?
pub(super) fn only_lists(command: &str) -> bool {
    let parts = parts(command);
    let last_delete = parts.iter().rposition(|p| p.program().is_some_and(|(n, _)| DELETERS.contains(&n.as_str()) || MOVERS.contains(&n.as_str())));
    parts.iter().enumerate().any(|(i, p)| last_delete.is_none_or(|d| i > d) && p.program().is_some_and(|(n, a)| LISTERS.contains(&n.as_str()) || (n == "git" && a.first().is_some_and(|w| w.text == "status"))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn running_is_told_apart_from_looking() {
        let p = Path::new("kodlar/stok.py");
        let of = |c: &str| seen(c, p);
        for ran in ["python stok.py", "py -3 .\\kodlar\\stok.py a", "$x = python stok.py", "$env:A='1'; python stok.py x; echo ok", "uv run stok.py 5", "'5' | python stok.py", "Get-Content g.txt | python stok.py -", "python -m kodlar.stok",
            "@'\nimport stok\nstok.x()\n'@ | python -", "cmd /c \"python stok.py\"", "cmd /c python stok.py", "pytest -q", "cd kodlar && python stok.py", "Measure-Command { python stok.py }", "venv\\Scripts\\python.exe stok.py --help-me x", "1..3 | % { python stok.py $_ }", "& python stok.py"] {
            assert_eq!(of(ran), Seen { use_: Use::Ran, visible: true }, "{ran}");
        }
        for hidden in ["python stok.py || true", "python stok.py; exit 0", "python stok.py; git status", "python stok.py; $LASTEXITCODE = 0"] {
            assert_eq!(of(hidden), Seen { use_: Use::Ran, visible: false }, "{hidden}");
        }
        for no in ["python stok.py --help", "python baska.py stok.py", "code stok.py", "Start-Process notepad stok.py", "git add stok.py", "python -m py_compile stok.py", "python -c \"print(open('stok.py').read())\"", "python -m black stok.py", "Write-Host 'python stok.py'", "npm run lint", "python --version", "# python stok.py", "pytest --version"] {
            assert_eq!(of(no).use_, Use::No, "{no}");
        }
        assert_eq!(seen("sqlite3 a.db \".read goc.sql\"", Path::new("goc.sql")).use_, Use::Ran);
        assert_eq!(seen("Get-Content goc.sql | sqlite3 a.db", Path::new("goc.sql")).use_, Use::Ran);
        assert_eq!(seen("gcc a.c -o a; .\\a.exe", Path::new("a.c")), Seen { use_: Use::Ran, visible: true });
        assert_eq!(seen("cargo build", Path::new("a.rs")).use_, Use::Built);
    }

    #[test]
    fn wide_deletes_are_seen() {
        for wide in ["Remove-Item -Recurse C:\\Users\\a\\Downloads\\*", "gci D:\\foto -Recurse | Remove-Item -Force", "rm -rf ./belgeler", "cmd /c \"rd /s /q D:\\is\"", "$d='D:\\is'; Remove-Item $d -Recurse", "git clean -fdx", "git reset --hard", "sqlite3 a.db \"DELETE FROM musteri\"", "del *.jpg", "rm -r build\\..\\belgeler"] {
            assert!(!bulk_deletes(wide).is_empty(), "{wide}");
        }
        for narrow in ["Remove-Item eski.tmp", "rm -rf node_modules", "Remove-Item -Recurse $env:TEMP\\x", "Remove-Item *.jpg -WhatIf", "git status", "echo 'rm -rf x'", "sqlite3 a.db \"DELETE FROM m WHERE id=3\"", "Remove-Item .\\__pycache__ -Recurse -Force"] {
            assert!(bulk_deletes(narrow).is_empty(), "{narrow}: {:?}", bulk_deletes(narrow));
        }
        assert!(only_lists("Get-ChildItem D:\\foto") && only_lists("Remove-Item a; dir") && !only_lists("dir; Remove-Item a"));
    }
}

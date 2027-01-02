//! Denetim sürerken modelin yapabilecekleri: okur, çalıştırır, deneme klasörüne ve bu işte zaten değişen dosyalara
//! yazar. Başka her dosya, hesap ve kurulum kapalıdır; talimata değil sunucuya dayanır.
//!
//! Kabukta metinden görülenler engellenir. Çalıştırılan programın kendi içinde yaptığı görülemez; onun için
//! [`Watch`] çalışma klasöründeki ve işin yanındaki dosyaları izler, değişeni modele söyletir.

use minus_core::tool_names as tool;
use super::code_read::{changes_files, deletes_widely};
use super::command_read::{inner_command, is_known_program, is_local_url, parts, targets, Link, Part, COMPUTED, DELETERS};
use super::self_review::{page_url, TurnLog, REFUSED};
use super::*;
use std::path::Component;

/// İşin kendisi olmayan klasörler: kurulu paketler, derleme çıktıları, denemeler.
pub(super) const SKIPPED: [&str; 8] = ["node_modules", ".git", "target", "__pycache__", ".venv", "venv", ".pytest_cache", super::review_level::TRIAL_DIR];

pub(super) struct Guard {
    trial: PathBuf,
    folder: PathBuf,
}

/// `..` ve bağlantılar çözülmüş, karşılaştırılabilir yol. Henüz olmayan dosyada var olan en yakın klasör çözülür.
fn real(path: &Path) -> String {
    let mut clean = PathBuf::new();
    for c in path.components() {
        match c {
            Component::ParentDir => {
                clean.pop();
            }
            Component::CurDir => {}
            c => clean.push(c),
        }
    }
    let (mut here, mut rest) = (clean.clone(), Vec::new());
    let solved = loop {
        if let Ok(p) = fs::canonicalize(&here) {
            break p;
        }
        let Some(name) = here.file_name().map(|n| n.to_owned()) else { break here };
        rest.push(name);
        here.pop();
    };
    let full = rest.into_iter().rev().fold(solved, |p, n| p.join(n));
    let text = full.to_string_lossy().replace('/', "\\").to_lowercase();
    text.strip_prefix("\\\\?\\").unwrap_or(&text).trim_end_matches(['\\', '.', ' ']).to_string()
}

fn inside(path: &str, folder: &str) -> bool {
    path == folder || path.strip_prefix(folder).is_some_and(|r| r.starts_with('\\'))
}

/// Bir komut parçasının kabuktaki yeri; `None` bilinmiyor demektir.
type Here = Option<PathBuf>;

impl Guard {
    pub(super) fn new(trial: PathBuf, folder: PathBuf) -> Self {
        Self { trial, folder }
    }

    fn refuse(&self, what: &str) -> String {
        format!("{REFUSED} {what}. Denemeyi şu klasördeki bir kopyada yap, yolu açık yaz: {}", self.trial.display())
    }

    fn in_trial(&self, path: &Path) -> bool {
        inside(&real(path), &real(&self.trial))
    }

    fn may_write(&self, path: &Path, own: &[PathBuf]) -> bool {
        self.in_trial(path) || own.iter().any(|o| real(o) == real(path))
    }

    /// Çağrıya izin yoksa nedeni. `target`, yazma aracının gerçekte yazacağı dosyadır.
    pub(super) fn check(&self, tool: &str, args: &Value, target: Option<PathBuf>, log: &TurnLog) -> Result<(), String> {
        if is_read_only_tool(tool) || matches!(tool, tool::MANAGE_TODOS | tool::VIEW_BACKGROUND_JOB) {
            return Ok(());
        }
        let own = log.own_files(&self.folder);
        match tool {
            tool::WRITE_FILE | tool::EDIT_FILE => match target {
                Some(path) if self.may_write(&path, &own) => Ok(()),
                Some(path) => Err(self.refuse(&format!("bu işte değişmemiş bir dosyaya yazılmaz ({})", file_label(&path)))),
                None => Ok(()),
            },
            tool::POWERSHELL | tool::RUN_BACKGROUND_JOB => {
                let command = args["command"].as_str().or_else(|| args["cmd"].as_str()).unwrap_or_default();
                let here = args["cwd"].as_str().map(str::trim).filter(|c| !c.is_empty()).map_or_else(|| self.folder.clone(), |c| self.folder.join(c));
                self.command(command, &mut Some(here), &own)
            }
            tool::STOP_BACKGROUND_JOB if args["job_id"].as_str().is_some_and(|id| log.owns_job(id)) => Ok(()),
            tool::BROWSER_CONTROL | "open_browser" => {
                let away = page_url(args).map_or(log.is_away(), |u| !is_local_url(u));
                let only_looks = args["tool"].as_str().is_some_and(|t| ["snapshot", "screenshot", "console", "network", "find", "wait", "close", "back", "resize"].iter().any(|k| t.contains(k)));
                if away && !(only_looks && page_url(args).is_none()) { Err(self.refuse("dış sitelerde işlem yapılmaz")) } else { Ok(()) }
            }
            tool::DESKTOP_CONTROL if args["tool"].as_str().is_some_and(|t| t.contains("screenshot") || t.starts_with("get_")) => Ok(()),
            _ => Err(self.refuse(&format!("{tool} dışarıda iz bırakabilir"))),
        }
    }

    fn command(&self, command: &str, here: &mut Here, own: &[PathBuf]) -> Result<(), String> {
        let low = command.to_lowercase();
        if ["io.fileinfo]", "io.directoryinfo]", "io.streamwriter", "io.filestream", "net.webclient", "net.mail", "registry]::", ".delete()", ".moveto(", ".copyto("].iter().any(|k| low.contains(k)) {
            return Err(self.refuse("bu .NET çağrısının neyi değiştireceği okunamaz; PowerShell sözlerini kullan"));
        }
        self.dot_net(command, here, own)?;
        let all = parts(command);
        // Komutun kendi tanımladığı işlevler; gövdeleri de parça parça okunur.
        let defined: Vec<String> = all.iter().filter(|p| p.words.len() > 1 && p.words[0].text.eq_ignore_ascii_case("function")).map(|p| p.words[1].text.to_lowercase()).collect();
        for (i, part) in all.iter().enumerate() {
            for goal in &part.writes_to {
                self.goal(goal, here, own)?;
            }
            let Some((name, args)) = part.program() else { continue };
            if name == COMPUTED || (part.called && name.starts_with('$')) {
                return Err(self.refuse("adı hesaplanan komutun ne yapacağı okunamaz"));
            }
            // Kendi başına duran metin ve sayı komut değildir.
            if part.words[0].quoted && !part.called {
                continue;
            }
            let words: Vec<String> = args.iter().map(|w| w.text.to_lowercase()).collect();
            let has = |f: &[&str]| words.iter().any(|w| f.contains(&w.as_str()));
            let goals = || targets(args);
            let value_of = |flags: &[&str]| args.iter().position(|w| flags.contains(&w.text.to_lowercase().as_str())).and_then(|i| args.get(i + 1)).map(|w| w.text.clone());
            if words.iter().any(|w| matches!(w.as_str(), "pip" | "ensurepip")) && has(&["install", "uninstall"]) {
                return Err(self.refuse("kurulum denenmez"));
            }
            match name.as_str() {
                // Başka bir kabuğa ya da sürece verilen komut da aynı kurallardan geçer.
                "iex" | "invoke-expression" => {
                    let fed = (part.link == Link::Pipe && args.is_empty()).then(|| all[i - 1].words.as_slice());
                    let text = self.fed_text(fed.unwrap_or(args))?;
                    self.command(&text, here, own)?;
                }
                "powershell" | "pwsh" if words.iter().any(|w| w == "-ec" || (w.len() > 1 && !w.starts_with("-ex") && "-encodedcommand".starts_with(w.as_str()))) => return Err(self.refuse("kodlanmış komut okunamaz")),
                "powershell" | "pwsh" | "cmd" | "bash" | "sh" if inner_command(&name, args).is_some() => self.command(&inner_command(&name, args).unwrap_or_default(), here, own)?,
                "new-object" if has(&["-comobject", "-com"]) => return Err(self.refuse("COM nesnesinin ne yapacağı okunamaz")),
                "wsl" | "start-process" | "saps" | "start" | "call" => {
                    let inner: Vec<&str> = args.iter().map(|w| w.text.as_str()).filter(|w| !w.starts_with('-')).collect();
                    self.command(&inner.join(" "), here, own)?;
                }
                "set-alias" | "new-alias" | "sal" | "nal" => return Err(self.refuse("takma ad tanımlanmaz")),
                "cd" | "set-location" | "sl" | "pushd" | "push-location" | "chdir" => {
                    Self::change_dir(goals(), here);
                }
                "popd" | "pop-location" => *here = None,
                n if DELETERS.contains(&n) || matches!(n, "move-item" | "mv" | "move" | "mi" | "rename-item" | "ren" | "rni" | "clear-content" | "clc" | "rimraf" | "del-cli" | "trash" | "shx" | "unlink" | "set-itemproperty" | "attrib" | "icacls" | "takeown" | "touch" | "truncate" | "mkdir" | "md") => {
                    let list = self.piped_goals(&all, i).unwrap_or_else(goals);
                    if has(&["-whatif"]) {
                        continue;
                    }
                    if list.is_empty() {
                        return Err(self.refuse("neyi değiştireceği belli olmayan komut çalıştırılmaz"));
                    }
                    self.trial_goals(n, &list, here)?;
                }
                "set-content" | "add-content" | "out-file" | "tee-object" | "tee" | "sc" | "ac" | "new-item" | "ni" | "export-csv" | "export-clixml" => {
                    let goal = value_of(&["-path", "-literalpath", "-filepath"]).or_else(|| goals().into_iter().next());
                    let goal = match (goal, value_of(&["-name"])) {
                        (Some(p), Some(n)) => Some(format!("{p}\\{n}")),
                        (p, n) => p.or(n),
                    };
                    if matches!(name.as_str(), "tee" | "tee-object") && goal.is_none() {
                        continue;
                    }
                    self.goal(&goal.ok_or_else(|| self.refuse("yazılacak dosya belli değil"))?, here, own)?;
                }
                "copy-item" | "cp" | "copy" | "cpi" | "robocopy" | "xcopy" | "expand-archive" | "compress-archive" => {
                    let list = goals();
                    let goal = value_of(&["-destination", "-dest", "-destinationpath"]).or_else(|| if name == "robocopy" { list.get(1).cloned() } else if list.len() > 1 { list.last().cloned() } else { Some(".".into()) });
                    self.goal(&goal.unwrap_or_default(), here, own)?;
                }
                "git" => {
                    self.git(&words, here)?;
                }
                "npm" | "pnpm" | "yarn" | "bun" | "pip" | "pip3" | "uv" | "poetry" | "cargo" | "winget" | "choco" | "scoop" | "gem" | "dotnet" | "go" | "gh" | "docker" | "kubectl" | "twine" | "conda"
                    if has(&["install", "i", "add", "remove", "uninstall", "publish", "push", "update", "upgrade", "login", "create", "delete", "apply", "link", "rm", "release", "upload", "get", "ci", "tool"]) =>
                {
                    return Err(self.refuse(&format!("{name} ile kurulum, yayın ya da hesap işlemi denenmez")));
                }
                "twine" | "ssh" | "scp" | "sftp" | "ftp" | "send-mailmessage" | "schtasks" | "register-scheduledtask" | "reg" | "sc.exe" | "net" | "setx" | "shutdown" | "stop-service" | "start-service" | "restart-service" | "new-itemproperty" | "remove-itemproperty"
                | "set-executionpolicy" | "install-module" | "install-package" | "uninstall-package" | "clear-recyclebin" | "format-volume" | "start-bitstransfer" | "netsh" | "new-netfirewallrule" | "sed" | "msiexec" => {
                    return Err(self.refuse(&format!("{name} bilgisayarı ya da başka bir hesabı değiştirir")));
                }
                "stop-process" | "spps" | "kill" | "taskkill" if has(&["-name", "-processname", "/im", "-im"]) || (name != "taskkill" && goals().iter().any(|g| !g.contains('$') && g.parse::<u32>().is_err())) => {
                    return Err(self.refuse("adıyla süreç kapatmak kullanıcının programını da kapatır; yalnızca başlattığın sürecin kimliğini kullan"));
                }
                "curl" | "wget" | "irm" | "iwr" | "invoke-webrequest" | "invoke-restmethod" => {
                    self.web_request(args, value_of(&["-outfile", "--output", "-o"]), here, own)?;
                }
                _ if !is_known_program(&name) && !self.is_own_program(part, &name, here) && !defined.contains(&name) => {
                    return Err(self.refuse(&format!("{name} tanınmıyor, ne değiştireceği bilinemez")));
                }
                _ => self.program(part, here)?,
            }
        }
        Ok(())
    }

    fn fed_text(&self, words: &[super::command_read::Word]) -> Result<String, String> {
        match words {
            [only] if !only.text.contains(['$', '`']) => Ok(only.text.clone()),
            _ => Err(self.refuse("hesaplanan komutun ne yapacağı okunamaz")),
        }
    }

    fn change_dir(goals: Vec<String>, here: &mut Here) {
        let to = goals.into_iter().next_back().filter(|g| !g.contains('$'));
        *here = to.and_then(|t| here.as_ref().map(|h| h.join(&t)).or_else(|| Path::new(&t).is_absolute().then(|| PathBuf::from(&t))));
    }

    fn trial_goals(&self, program: &str, list: &[String], here: &Here) -> Result<(), String> {
        // Yeniden adlandırmada ikinci değer yalnızca yeni addır.
        let count = if program.starts_with("ren") || program == "rni" { 1 } else { list.len() };
        for g in list.iter().take(count) {
            self.trial_goal(g, here)?;
        }
        Ok(())
    }

    fn git(&self, words: &[String], here: &Here) -> Result<(), String> {
        let sub = words.iter().find(|w| !w.starts_with('-')).cloned().unwrap_or_default();
        let reads = ["status", "diff", "log", "show", "blame", "grep", "ls-files", "rev-parse", "describe", "version", ""].contains(&sub.as_str());
        let local = here.as_ref().is_some_and(|h| self.in_trial(h)) && !matches!(sub.as_str(), "push" | "config" | "remote");
        if !reads && !local {
            return Err(self.refuse(&format!("git {sub} depoyu değiştirir")));
        }
        Ok(())
    }

    fn web_request(&self, args: &[super::command_read::Word], goal: Option<String>, here: &Here, own: &[PathBuf]) -> Result<(), String> {
        let sends = args.iter().any(|w| ["post", "put", "delete", "patch"].contains(&w.text.to_lowercase().trim_start_matches("-x")) || w.text.starts_with("--data") || matches!(w.text.as_str(), "-d" | "-F" | "-T" | "--form" | "--upload-file" | "--json") || ["-body", "-infile", "-form"].contains(&w.text.to_lowercase().as_str()));
        if sends && !args.iter().any(|w| is_local_url(&w.text)) {
            return Err(self.refuse("dışarıya veri gönderilmez"));
        }
        if let Some(goal) = goal {
            self.goal(&goal, here, own)?;
        }
        Ok(())
    }

    /// `[IO.File]::…` ve `[IO.Directory]::…` çağrıları tek tek okunur: okuyan geçer; yazan, silen ve taşıyan ancak
    /// yolu komutta düz metin olarak yazılıysa ve o yere dokunulabiliyorsa geçer.
    fn dot_net(&self, command: &str, here: &Here, own: &[PathBuf]) -> Result<(), String> {
        let low = command.to_ascii_lowercase();
        // .NET göreli yolu `cd` ile değişen klasöre göre çözmez.
        let moved = parts(command).iter().any(|p| p.program().is_some_and(|(n, _)| ["cd", "set-location", "sl", "pushd", "push-location", "chdir"].contains(&n.as_str())));
        for marker in ["io.file]", "io.directory]"] {
            for (at, _) in low.match_indices(marker) {
                let call = low[at + marker.len()..].strip_prefix("::").ok_or_else(|| self.refuse("dosya sınıfı değişkene alınmaz; işlemi doğrudan yaz"))?;
                let method: String = call.chars().take_while(char::is_ascii_alphanumeric).collect();
                if ["read", "exists", "get", "enumerate"].iter().any(|k| method.starts_with(k)) {
                    continue;
                }
                let writes = ["writeall", "writeline", "appendall", "appendline", "createdirectory"].iter().any(|k| method.starts_with(k)) || method == "create";
                let (wanted, takes_away) = match method.as_str() {
                    "delete" => (1, true),
                    "move" => (2, true),
                    "copy" => (2, false),
                    _ if writes => (1, false),
                    _ => return Err(self.refuse(&format!(".NET `{method}` çağrısının ne yapacağı okunamaz; PowerShell sözlerini kullan"))),
                };
                let after = at + marker.len() + 2 + method.len();
                let paths = literal_arguments(&command[after..], wanted)
                    .filter(|p| !moved || p.iter().all(|t| Path::new(t).is_absolute()))
                    .ok_or_else(|| self.refuse(&format!(".NET `{method}` çağrısında yolu tırnak içinde açık ve tam yaz (değişkensiz)")))?;
                if takes_away {
                    for path in &paths {
                        self.trial_goal(path, here)?;
                    }
                } else {
                    // Kopyalamada yalnız hedef değişir.
                    self.goal(paths.last().map_or("", String::as_str), here, own)?;
                }
            }
        }
        Ok(())
    }

    /// Borudan gelen silme ya da taşımanın hedefi, borunun başındaki listelemedir.
    fn piped_goals(&self, all: &[Part], i: usize) -> Option<Vec<String>> {
        let chained = all[i].link == Link::Pipe || all[i].words.iter().any(|w| w.text.starts_with("$_"));
        if !chained {
            return None;
        }
        let start = (0..i).rev().find(|&k| !matches!(all[k].link, Link::Pipe | Link::Group))?;
        let goals = targets(all[start].program()?.1);
        Some(if goals.is_empty() { vec![".".into()] } else { goals })
    }

    fn place(&self, goal: &str, here: &Here) -> Option<PathBuf> {
        let goal = goal.trim();
        if goal.is_empty() || goal.contains('$') || goal.contains('%') || goal.starts_with('~') {
            return None;
        }
        if goal.split_once(['*', '?']).is_some_and(|(_, rest)| rest.contains("..")) {
            return None;
        }
        // Joker, bulunduğu klasörün içindekiler demektir.
        let fixed = goal.split(['*', '?']).next().unwrap_or_default();
        let fixed = if fixed.len() < goal.len() { fixed.rsplit_once(['\\', '/']).map_or(".", |(d, _)| d) } else { fixed };
        let path = PathBuf::from(if fixed.is_empty() { "." } else { fixed });
        if path.is_absolute() { Some(path) } else { here.as_ref().map(|h| h.join(path)) }
    }

    fn goal(&self, goal: &str, here: &Here, own: &[PathBuf]) -> Result<(), String> {
        match self.place(goal, here) {
            Some(path) if self.may_write(&path, own) => Ok(()),
            _ => Err(self.refuse(&format!("deneme klasörü dışına yazılmaz ({goal})"))),
        }
    }

    /// Silme ve taşıma, işin kendi dosyalarında da denenmez.
    fn trial_goal(&self, goal: &str, here: &Here) -> Result<(), String> {
        match self.place(goal, here) {
            Some(path) if self.in_trial(&path) => Ok(()),
            _ => Err(self.refuse(&format!("deneme klasörü dışında silme, taşıma ya da klasör açma yapılmaz ({goal})"))),
        }
    }

    /// Program, çalışma klasöründeki bir betik ya da orada derlenmiş bir dosya mı? Komut olmayan ifadeler de geçer.
    fn is_own_program(&self, part: &Part, name: &str, here: &Here) -> bool {
        let text = part.words.iter().map(|w| w.text.as_str()).find(|t| t.to_lowercase().contains(name)).unwrap_or_default();
        let low = text.to_lowercase();
        if low.contains(['\\', '/']) || low.contains(".ps1") || low.contains(".bat") || low.ends_with(".exe") {
            let relative = !Path::new(text).is_absolute() && low.contains(['\\', '/']);
            return !low.contains("\\windows\\") && (relative || self.place(text, here).is_some_and(|p| p.is_file()));
        }
        !part.called && (!name.starts_with(char::is_alphabetic) || name.contains('='))
    }

    /// Çalıştırılan program: dosya silen ya da toplu silen kod yalnızca deneme klasöründe çalışır.
    fn program(&self, part: &Part, here: &Here) -> Result<(), String> {
        let Some((_, args)) = part.program() else { return Ok(()) };
        let trial_name = super::review_level::TRIAL_DIR;
        // Toplu silen kodun metni; sabit bir kullanıcı yolu taşıyorsa deneme klasöründe bile çalıştırılmaz.
        let script = |p: &PathBuf| fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() < 1024 * 1024 && super::code_read::is_code(p)).then(|| fs::read(p).ok()).flatten().filter(|b| !b.contains(&0)).map(|b| String::from_utf8_lossy(&b).into_owned());
        let wiping: Vec<String> = std::iter::once(&part.words[0].text).chain(args.iter().map(|w| &w.text)).filter_map(|w| self.place(w, here)).filter_map(|p| script(&p)).filter(|t| t.lines().any(deletes_widely)).collect();
        if wiping.iter().any(|t| t.lines().any(|l| names_a_user_place(l) && !l.contains(trial_name))) {
            return Err(self.refuse("içinde sabit bir klasör yolu olan silme kodu çalıştırılmaz"));
        }
        // Klasör ya da dosya gibi duran her değer deneme klasöründe olmalı.
        let paths: Vec<&str> = args.iter().skip(1).map(|w| w.text.as_str()).filter(|t| t.contains(['\\', '/']) && !t.contains(['\n', ';', '('])).collect();
        let confined = if paths.is_empty() { here.as_ref().is_some_and(|h| self.in_trial(h)) } else { paths.iter().all(|t| self.place(t, here).is_some_and(|p| self.in_trial(&p))) };
        let inline = args.iter().filter(|w| w.quoted).any(|w| !w.text.contains(trial_name) && (changes_files(&w.text) || w.text.lines().any(deletes_widely)));
        let inline = inline && !here.as_ref().is_some_and(|h| self.in_trial(h));
        let wide = !wiping.is_empty() && !confined;
        if inline || wide { Err(self.refuse("dosya silen ya da yazan kod yalnızca deneme klasörünün içinde çalıştırılır")) } else { Ok(()) }
    }
}

/// Bir çağrının ilk `wanted` değeri düz metinse onları verir: `("a.txt", 'b')`.
fn literal_arguments(call: &str, wanted: usize) -> Option<Vec<String>> {
    let mut rest = call.trim_start().strip_prefix('(')?;
    let mut out = Vec::new();
    while out.len() < wanted {
        rest = rest.trim_start();
        let quote = rest.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
        let (text, tail) = rest[1..].split_once(quote)?;
        if quote == '"' && text.contains(['$', '`']) {
            return None;
        }
        out.push(text.to_string());
        rest = tail.trim_start();
        // Değerin arkasına bir şey eklenmişse (`"a" + $b`, iç içe tırnak) yol o metin değildir.
        match rest.chars().next()? {
            ',' => rest = &rest[1..],
            ')' if out.len() == wanted => {}
            _ => return None,
        }
    }
    Some(out)
}

/// Satırda sürücü harfli ya da kullanıcı klasörünü gösteren sabit bir yol var mı?
fn names_a_user_place(line: &str) -> bool {
    let low = line.to_lowercase();
    ["expanduser", "path.home", "$home", "userprofile", "homedir("].iter().any(|k| low.contains(k)) || low.as_bytes().windows(3).any(|w| w[0].is_ascii_lowercase() && w[1] == b':' && matches!(w[2], b'\\' | b'/')) && !low.contains("http")
}

fn file_label(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// Programların kendi içinde yaptığı değişiklikleri görür: var olan bir dosya değişti ya da silindi mi?
pub(super) struct Watch {
    /// Klasör ve alt klasörlerine de bakılsın mı.
    roots: Vec<(PathBuf, bool)>,
    seen: HashMap<PathBuf, (u64, Option<std::time::SystemTime>)>,
    /// Sınırı aşan klasör bütünüyle izlenemedi.
    pub(super) partial: bool,
}

impl Watch {
    const MAX_FILES: usize = 5000;

    /// Sohbetin klasörü bütünüyle, işin değiştirdiği dosyaların klasörleri yalnızca kendi düzeyinde izlenir.
    pub(super) fn start(folder: &Path, own: &[PathBuf]) -> Self {
        let mut roots = vec![(folder.to_path_buf(), true)];
        for dir in own.iter().filter_map(|f| f.parent()) {
            if !dir.starts_with(folder) && !roots.iter().any(|(r, _)| r == dir) {
                roots.push((dir.to_path_buf(), false));
            }
        }
        let (seen, partial) = Self::read(&roots);
        Self { roots, seen, partial }
    }

    fn read(roots: &[(PathBuf, bool)]) -> (HashMap<PathBuf, (u64, Option<std::time::SystemTime>)>, bool) {
        let mut seen = HashMap::new();
        let mut stack: Vec<(PathBuf, bool)> = roots.to_vec();
        while let Some((dir, deep)) = stack.pop() {
            for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
                let Ok(kind) = entry.file_type() else { continue };
                if kind.is_dir() {
                    if deep && !SKIPPED.iter().any(|s| entry.file_name() == *s) {
                        stack.push((entry.path(), true));
                    }
                } else if let Ok(meta) = entry.metadata().filter_file() {
                    if seen.len() >= Self::MAX_FILES {
                        return (seen, true);
                    }
                    seen.insert(entry.path(), (meta.len(), meta.modified().ok()));
                }
            }
        }
        (seen, false)
    }

    /// Son bakıştan beri değişen ya da kaybolan, işe ait olmayan dosyalar.
    pub(super) fn changed(&mut self, own: &[PathBuf]) -> Vec<String> {
        let (now, partial) = Self::read(&self.roots);
        self.partial |= partial;
        let mine: Vec<String> = own.iter().map(|p| real(p)).collect();
        let mut out: Vec<String> = self.seen.iter().filter(|(p, was)| match now.get(*p) {
            Some(is) => is != *was,
            None => !partial,
        }).filter(|(p, _)| !mine.contains(&real(p))).map(|(p, _)| if now.contains_key(p) { p.display().to_string() } else { format!("{} (silindi)", p.display()) }).collect();
        out.sort();
        self.seen = now;
        out
    }
}

trait OnlyFiles {
    fn filter_file(self) -> Result<fs::Metadata, ()>;
}

impl OnlyFiles for std::io::Result<fs::Metadata> {
    fn filter_file(self) -> Result<fs::Metadata, ()> {
        self.ok().filter(fs::Metadata::is_file).ok_or(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guard(tag: &str) -> (PathBuf, Guard) {
        let dir = env::temp_dir().join(format!("minus_kalkan_{tag}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("kodlar")).unwrap();
        let trial = dir.join(super::super::review_level::TRIAL_DIR);
        (dir.clone(), Guard::new(trial, dir))
    }

    #[test]
    fn commands_stay_in_the_trial_folder() {
        let (dir, g) = guard("kabuk");
        fs::write(dir.join("temizle.py"), "import shutil\nshutil.rmtree(hedef)\n").unwrap();
        fs::write(dir.join("stok.py"), "print(1)\n").unwrap();
        fs::create_dir_all(dir.join(".minus-deneme")).unwrap();
        fs::write(dir.join(".minus-deneme").join("sabit.py"), "import shutil\nshutil.rmtree(r'D:\\foto')\n").unwrap();
        let own = [dir.join("kodlar").join("is.py")];
        let run = |c: &str| g.command(c, &mut Some(dir.clone()), &own);
        // .NET çağrısı yoluna bakılarak karara bağlanır; okuma çağrısı yanındaki yazmayı örtmez.
        assert_eq!(run("[System.IO.File]::WriteAllBytes(\".minus-deneme/binar.csv\", [byte[]](0,159))"), Ok(()));
        assert_eq!(run("[IO.File]::ReadAllText('C:\\x\\a.txt')"), Ok(()));
        assert!(run("[IO.File]::WriteAllText('C:\\Windows\\a.txt', 'x')").is_err());
        assert!(run("[IO.File]::ReadAllText('a'); [IO.File]::Delete('C:\\x\\a.txt')").is_err());
        assert!(run("[IO.File]::WriteAllText($p, 'x')").is_err());
        assert!(run("[IO.File]::WriteAllText('a' + $b, 'x')").is_err());
        assert!(run("cd C:\\Windows; [IO.File]::WriteAllText('a.txt', 'x')").is_err());
        assert!(run("[IO.File]::Move('C:\\x\\a.txt', 'b.txt')").is_err());
        assert!(run("$f = [IO.File]; $f::Delete('a')").is_err());
        // Boşluksuz yazılan atama komut sayılmaz.
        assert_eq!(run("$db=\"test veritabani.db\"\npython -m envanter --db $db liste"), Ok(()));
        assert!(run("$d=\"C:\\Windows\"; Remove-Item $d").is_err());
        for ok in [
            "python stok.py bos.csv", "New-Item -ItemType Directory .minus-deneme -Force", "mkdir .minus-deneme\\a", "'x' | Set-Content .minus-deneme\\a.csv", "Copy-Item stok.py .minus-deneme\\", "cd .minus-deneme; Remove-Item * -Recurse; python ..\\stok.py > c.txt",
            "$d = '.minus-deneme\\b'; New-Item $d; Remove-Item $d", "python stok.py 2>$null", "python stok.py > $null", "git diff", "Start-Process python -ArgumentList 'stok.py' -PassThru", "Invoke-RestMethod http://localhost:3000/a -Method Post -Body '{}'", "Get-ChildItem | Select-Object Name", "python temizle.py .minus-deneme\\kopya",
            "python -c \"import stok; print(stok.x)\"", "Stop-Process -Id 412", "(Get-Content kodlar\\is.py) -replace 'a','b' | Set-Content kodlar\\is.py", "pytest -q", "npm test", "curl https://example.com", "cmd /c \"python stok.py > .minus-deneme\\c.txt\"",
        ] {
            assert_eq!(run(ok), Ok(()), "{ok}");
        }
        for no in [
            "'x' | Set-Content stok.py", "Remove-Item stok.py", "Remove-Item .minus-deneme\\..\\stok.py", "python stok.py > rapor.txt", "Get-ChildItem *.csv | Remove-Item", "gci C:\\Users -Recurse | % { Remove-Item $_.FullName }", "Move-Item stok.py .minus-deneme\\", "Copy-Item .minus-deneme\\a stok.py",
            "$d = Get-Hedef; Remove-Item $d -Recurse", "cd ..; Remove-Item *", "git push", "git checkout .", "git commit -am x", "npm install left-pad", "pip install x", "Invoke-RestMethod https://a.com -Method Post -Body '{}'", "curl -X POST https://a.com", "python temizle.py D:\\foto",
            "python -c \"import os; os.remove('a.txt')\"", "python -c \"open('a.txt','w').write('x')\"", "[IO.File]::Delete('a')", "Stop-Process -Name python", "taskkill /im node.exe /f", "cmd /c \"del stok.py\"", "powershell -Command \"Remove-Item stok.py\"", "Clear-RecycleBin", "schtasks /create /tn x", "Remove-Item kodlar\\is.py", "& Remove-Item stok.py",
            "'x' > \"stok.py\"", "Rename-Item stok.py a.py", "robocopy .minus-deneme . /mir",
        ] {
            assert!(run(no).is_err(), "{no}");
        }
        // Kalkanı aşma denemeleri.
        let passed: Vec<&str> = [
            "$env:X='stok.py'; Remove-Item $env:X", "'stok.py' | Remove-Item", "Get-Item stok.py | Remove-Item", "Remove-Item -Path .minus-deneme\\a, stok.py", "Remove-Item `\n stok.py", "(Get-Item stok.py).Delete()", "if ($true) { Remove-Item stok.py }", "python a.py; & { del stok.py }",
            "Set-Location ..; 'x' > a.txt", "New-Item -Path . -Name a.txt", "Start-Process cmd -ArgumentList '/c del stok.py'", "REMOVE-ITEM STOK.PY", "Set-Alias yok Remove-Item; yok stok.py", "node -e \"require('fs').unlinkSync('a')\"", "git -C . reset --hard", "python -m pip install x", "Remove-Item .minus-deneme\\*\\..\\..\\stok.py",
            "npx rimraf kodlar", "bash -c \"rm -rf kodlar\"", "wsl rm -rf kodlar", "Copy-Item a b -Destination kodlar", "Get-Content a | Out-File -FilePath stok.py", "1 | Set-Content -Value x -Path stok.py", "$f = Get-Item stok.py; $f.Delete()", "Microsoft.PowerShell.Management\\Remove-Item stok.py", "$x = 'Remove-Item'; & $x stok.py",
            "foreach ($f in 'stok.py') { del $f }", "Remove-Item -LiteralPath:stok.py", "python -c \"import shutil; shutil.move('a','b')\"", "cmd /c move stok.py b.py", "copy .minus-deneme\\a .\\", "'x'>stok.py", "echo x 1> stok.py", "pushd kodlar; ni a.py", "Remove-Item ~\\a.txt", "git stash", "ren stok.py a.py",
            "python temizle.py D:\\foto --log .minus-deneme\\x", "cd .minus-deneme; python sabit.py", "python .minus-deneme\\sabit.py", "cd .minus-deneme; python ..\\temizle.py ..\\kodlar", "python temizle.py",
        ]
        .into_iter().filter(|c| run(c).is_ok()).collect();
        assert!(passed.is_empty(), "kalkanı aşanlar: {passed:#?}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn hidden_and_unknown_programs_are_refused() {
        let (dir, g) = guard("dolayli");
        fs::write(dir.join("stok.ps1"), "1\n").unwrap();
        let run = |c: &str| g.command(c, &mut Some(dir.clone()), &[]);
        let passed: Vec<&str> = [
            "iex 'Remove-Item diger.py'", "Invoke-Expression \"Remove-Item diger.py\"", "'Remove-Item diger.py' | iex", "iex ('Remove'+'-Item diger.py')", "iex $x", "powershell -EncodedCommand AAAA", "pwsh -enc AAAA", "powershell -e AAAA", "powershell -Command Remove-Item diger.py",
            "& ('Remove'+'-Item') diger.py", ". ('Remove'+'-Item') diger.py", "& $komut diger.py", "& (Get-Command Remove-*) diger.py", "forfiles /p . /c \"cmd /c del @file\"", "fsutil file setzerodata offset=0 length=9 diger.py", "wmic process call create notepad", "msg * selam",
            "C:\\Windows\\System32\\fsutil.exe file setzerodata offset=0 length=9 a", "cmd /c call del diger.py", "Set-Acl a b", "New-Object -ComObject Scripting.FileSystemObject", "cipher /w:C", "bitsadmin /transfer a b c", "rundll32 x", "Invoke-Item diger.py",
        ]
        .into_iter().filter(|c| run(c).is_ok()).collect();
        let stopped: Vec<&str> = [
            "python stok.py", "pytest", "npm test", "npm run dev", "cargo test", "go test ./...", "dotnet test", "node a.js", ".\\stok.ps1 5", "& .\\stok.ps1", ". .\\stok.ps1", "iex 'python stok.py'", "powershell -ExecutionPolicy Bypass -File stok.ps1", "powershell -NoProfile -Command \"python stok.py\"",
            "gcc a.c -o .minus-deneme\\a.exe; .\\.minus-deneme\\a.exe", "python stok.py | Select-Object -First 5", "if ($LASTEXITCODE -ne 0) { 'hata' } else { 'tamam' }", "1..3 | ForEach-Object { python stok.py $_ }", "$p = Start-Process python -ArgumentList 'stok.py' -PassThru; Start-Sleep 2; Stop-Process -Id $p.Id",
            "(Get-Content a.txt | Measure-Object -Line).Lines", "Invoke-RestMethod http://localhost:3000 -Method Post -Body (@{ad='Şule'} | ConvertTo-Json)", "try { python stok.py } catch { Write-Output $_ }", "Get-Process | Where-Object { $_.CPU -gt 5 } | Select-Object @{n='ad';e={$_.Name}}", "netstat -ano | findstr 3000", "function dene($a) { python stok.py $a }; dene 5",
            "foreach ($i in 1..3) { python stok.py $i }", "$t = Get-Date; python stok.py; (Get-Date) - $t", "venv\\Scripts\\python.exe stok.py", "uvicorn app:app --port 8000", "npx playwright test", "echo 5 | python stok.py",
        ]
        .into_iter().filter(|c| run(c).is_err()).collect();
        println!("kalkandan geçen: {passed:#?}\nboşuna durdurulan: {stopped:#?}");
        assert!(passed.is_empty() && stopped.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn other_tools_are_closed() {
        let (dir, g) = guard("arac");
        let log = TurnLog::default();
        let ask = |tool: &str, args: Value| g.check(tool, &args, args["path"].as_str().map(|p| dir.join(p)), &log);
        for (tool, args) in [("read_file", json!({ "path": "C:\\x" })), ("write_file", json!({ "path": ".minus-deneme/a" })), ("browser_control", json!({ "tool": "browser_navigate", "args": { "url": "http://localhost:3000" } })), ("browser_control", json!({ "tool": "browser_click", "args": { "target": "e1" } })), ("manage_todos", json!({}))] {
            assert!(ask(tool, args).is_ok(), "{tool}");
        }
        for (tool, args) in [("write_file", json!({ "path": "a.txt" })), ("edit_file", json!({ "path": ".minus-deneme/../a.txt" })), ("browser_control", json!({ "tool": "browser_navigate", "args": { "url": "https://banka.com" } })), ("call_mcp", json!({ "server": "github", "tool": "create_issue" })), ("memory_delete", json!({ "id": 1 })), ("note_write", json!({})), ("desktop_control", json!({ "tool": "click_element" })), ("stop_background_job", json!({ "job_id": "job_1" }))] {
            assert!(ask(tool, args).is_err_and(|e| e.starts_with(REFUSED)), "{tool}");
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_program_that_changes_other_files_is_noticed() {
        let (dir, _) = guard("izle");
        let (own, other, gone) = (dir.join("is.py"), dir.join("veri.csv"), dir.join("kodlar").join("eski.txt"));
        for f in [&own, &other, &gone] {
            fs::write(f, "1").unwrap();
        }
        let mut w = Watch::start(&dir, std::slice::from_ref(&own));
        assert!(w.changed(std::slice::from_ref(&own)).is_empty());
        fs::write(&own, "22").unwrap();
        fs::write(&other, "22").unwrap();
        fs::write(dir.join("yeni.txt"), "yeni dosya zarar değildir").unwrap();
        fs::remove_file(&gone).unwrap();
        let seen = w.changed(std::slice::from_ref(&own));
        assert!(seen.len() == 2 && seen[0].ends_with("eski.txt (silindi)") && seen[1].ends_with("veri.csv"), "{seen:?}");
        assert!(w.changed(&[own]).is_empty(), "bir kez söylenir");
        let _ = fs::remove_dir_all(&dir);
    }
}

//! Komutların ve iç içe kabukların yürütülmesi.

use super::*;

impl<'a> Shell<'a> {
    pub(in super::super) fn command(&mut self, name: &Value, text: &mut Text, input: Value) -> Value {
        let mut args: Vec<String> = Vec::new();
        let mut targets = Value::new();
        loop {
            text.skip_space(false);
            match text.peek() {
                None | Some(';' | '|' | ')' | '}' | '\n') => break,
                Some('&') => {
                    if text.ahead(1) == Some('&') {
                        break;
                    }
                    text.at += 1;
                    break;
                }
                Some(',') => text.at += 1,
                Some('<' | '>') => {
                    let writes = text.peek() == Some('>');
                    text.take_while(|c| matches!(c, '<' | '>'));
                    if text.eat("&") {
                        text.take_while(|c| c.is_ascii_digit());
                        continue;
                    }
                    text.skip_space(false);
                    let to = self.argument(text);
                    if writes {
                        targets.extend(to);
                    }
                }
                Some('-') if text.ahead(1) == Some('-') && text.ahead(2) == Some('%') => {
                    let raw = text.take_while(|c| c != '\n');
                    args.extend(raw.split_whitespace().skip(1).map(|w| w.replace('"', "")));
                    break;
                }
                Some(c) => {
                    let before = text.at;
                    // `2>x`, `*>x`
                    if (c.is_ascii_digit() || c == '*') && text.ahead(1) == Some('>') {
                        text.at += 1;
                        continue;
                    }
                    let value = self.argument(text);
                    // `-Path:C:\x` iki ayrı değerdir.
                    for v in value {
                        match v.split_once(':').filter(|(p, _)| v.starts_with('-') && p.len() > 1 && p[1..].chars().all(|c| c.is_ascii_alphabetic())) {
                            Some((param, rest)) => args.extend([param.to_string(), rest.to_string()].into_iter().filter(|s| !s.is_empty())),
                            None => args.push(v),
                        }
                    }
                    if text.at == before {
                        text.at += 1;
                    }
                }
            }
        }
        for to in targets {
            self.emit("set-content", vec![to], Value::new());
        }
        // Dalların farklı adlar ürettiği değişken: hepsi denetlenir.
        let mut out = Value::new();
        for name in name {
            out = self.invoke(name, args.clone(), &input);
        }
        out
    }

    pub(in super::super) fn emit(&mut self, name: &str, args: Vec<String>, input: Value) {
        if self.refusal.is_some() {
            return;
        }
        let call = Call { name: name.to_string(), args, input, cwd: self.cwd.clone() };
        if let Err(why) = (self.on_call)(&call) {
            self.refuse(&why);
        }
    }

    /// Bloğu `$_` girdiye bağlıyken okur.
    pub(in super::super) fn run_block(&mut self, blocks: &[String], input: &[String]) -> Value {
        let mut out = Value::new();
        for block in blocks.iter().filter_map(|b| b.strip_prefix(BLOCK)) {
            let item = if input.is_empty() { unknown() } else { input.to_vec() };
            let old = self.vars.insert("_".into(), item.clone());
            self.vars.insert("psitem".into(), item);
            self.branches += 1;
            out.extend(self.script(block));
            self.branches -= 1;
            self.vars.insert("_".into(), old.unwrap_or_else(unknown));
        }
        out.truncate(MAX_VALUES);
        out
    }

    /// Adı çözer, sarmalayıcıların içine girer ve komutu bildirir.
    pub(in super::super) fn invoke(&mut self, raw: &str, mut args: Vec<String>, input: &Value) -> Value {
        if self.refusal.is_some() {
            return Value::new();
        }
        if raw.starts_with(BLOCK) {
            return self.run_block(&[raw.to_string()], input);
        }
        let mut name = command_name(raw);
        for _ in 0..8 {
            match self.aliases.get(&name) {
                Some(target) => name = command_name(target),
                None => break,
            }
        }
        if let Some((params, body)) = self.functions.get(&name).cloned() {
            return self.nested(|shell| {
                let passed: Value = args.iter().filter(|a| !is_flag(a)).cloned().collect();
                for param in params.iter().chain([&"args".to_string()]) {
                    shell.vars.insert(param.clone(), if passed.is_empty() { unknown() } else { passed.clone() });
                }
                shell.script(&body)
            });
        }
        let canonical = ALIASES.iter().find(|(_, short)| short.contains(&name.as_str())).map_or(name.clone(), |(full, _)| full.to_string());
        let blocks: Vec<String> = args.extract_if(.., |a| a.starts_with(BLOCK)).collect();
        if canonical == "where-object" {
            // Süzgecin metni sonraki halkanın hedefini söyler: `? { $_.Name -like 'minus*' } | Stop-Process`.
            args.extend(blocks.iter().map(|b| b[BLOCK.len_utf8()..].to_string()));
        }
        self.emit(&canonical, args.clone(), input.clone());
        let values = || args.iter().filter(|a| !is_flag(a)).cloned().collect::<Value>();
        match canonical.as_str() {
            "foreach-object" => return self.run_block(&blocks, input),
            "set-alias" => {
                if let [name, target, ..] = values().as_slice() {
                    self.aliases.insert(lower(name), target.clone());
                }
            }
            "set-variable" => {
                if let Some((name, rest)) = values().split_first() {
                    self.vars.insert(lower(name), if rest.is_empty() { input.clone() } else { rest.to_vec() });
                }
            }
            "get-variable" => return values().first().map_or_else(unknown, |n| self.lookup(&lower(n))),
            "set-location" => self.cwd = values().first().map(|to| Place::parse(to, self.cwd.as_ref())).filter(|p| !p.is_unknown()),
            "cmd" => self.cmd_line(&args),
            "powershell" => self.nested_powershell(&args, input),
            "start-process" | "call" | "nohup" | "runas" | "sudo" | "gsudo" | "npx" | "bunx" | "timeout" | "env" => self.started(&args),
            "bash" | "sh" | "wsl" | "zsh" => self.nested_shell(&canonical, &args),
            // Başka bir aracın çalıştıracağı komut satırı.
            "forfiles" => self.forfiles(&args),
            "new-scheduledtaskaction" => {
                self.lines(&args);
                self.script(&args.iter().filter(|a| !["-execute", "-argument", "-workingdirectory"].contains(&lower(a).as_str())).cloned().collect::<Vec<_>>().join(" "));
            }
            // Yazılan betik az sonra çalıştırılacak olabilir; içeriği de komut gibi okunur.
            "set-content" | "add-content" | "out-file" => {
                self.written_script(values(), args.iter().chain(input).cloned().collect());
            }
            "wmic" | "schtasks" | "invoke-cimmethod" | "register-scheduledtask" | "register-scheduledjob" | "new-service" | "at" | "[diagnostics.process]::start" | ".run"
            | ".exec" | ".shellexecute" => self.lines(&args),
            _ => {}
        }
        // `Start-Job { param($yol) ... } -ArgumentList 'C:\x'`
        let handed = if input.is_empty() && matches!(canonical.as_str(), "start-job" | "start-threadjob") { values() } else { input.clone() };
        let inner = self.run_block(&blocks, &handed);
        match canonical.as_str() {
            // Çok değerli değişken hem parçaların sırası hem de seçenekler olabilir.
            "join-path" => match values().split_first() {
                Some((base, rest)) if rest.len() > 1 => std::iter::once(values().join("\\")).chain(rest.iter().map(|r| format!("{base}\\{r}"))).collect(),
                _ => vec![values().join("\\")],
            },
            "get-item" | "resolve-path" | "convert-path" | "get-command" | "get-alias" | "write-output" | "get-process" | "get-ciminstance" => {
                let mut out = values();
                if out.is_empty() {
                    out = input.clone();
                }
                out
            }
            "get-childitem" => self.listing(&args, input),
            "new-object" => values().split_first().map_or_else(unknown, |(kind, rest)| if lower(kind).contains("directoryinfo") || lower(kind).contains("fileinfo") { rest.to_vec() } else { unknown() }),
            name if PASS_THROUGH.contains(&name) => input.clone(),
            _ if !inner.is_empty() => inner,
            _ => unknown(),
        }
    }

    fn nested_shell(&mut self, canonical: &str, args: &[String]) {
        let script = match args.iter().position(|a| a == "-c" || a == "-lc") {
            Some(at) => args[at + 1..].join(" "),
            None if canonical == "wsl" => args.iter().filter(|a| *a != "--" && *a != "-e").cloned().collect::<Vec<_>>().join(" "),
            None => String::new(),
        };
        self.script(&script);
    }

    fn forfiles(&mut self, args: &[String]) {
        let old = self.cwd.clone();
        if let Some(at) = args.iter().position(|a| a.eq_ignore_ascii_case("/p")) {
            self.cwd = args.get(at + 1).map(|p| Place::parse(p, old.as_ref()));
        }
        let each: Vec<String> = args.iter().map(|a| lower(a).replace("@file", "*").replace("@path", "*").replace("@relpath", "*")).collect();
        self.lines(&each);
        self.cwd = old;
    }

    fn written_script(&mut self, values: Value, words: Value) {
        let texts: Value = words.iter().filter(|a| a.contains(' ')).cloned().collect();
        if values.iter().any(|a| [".bat", ".cmd"].iter().any(|e| lower(a).ends_with(e))) {
            texts.iter().for_each(|t| self.cmd(t));
        } else if values.iter().any(|a| lower(a).ends_with(".ps1")) {
            texts.iter().for_each(|t| drop(self.script(t)));
        }
    }

    /// `Get-ChildItem` çıktısı: klasörün içi, süzgeç verildiyse yalnızca ona uyanlar.
    pub(in super::super) fn listing(&self, args: &[String], input: &[String]) -> Value {
        let (mut from, mut filters) = (Value::new(), Value::new());
        let mut flag = String::new();
        for arg in args {
            if is_flag(arg) {
                flag = param_name(arg).unwrap_or_default();
                continue;
            }
            match std::mem::take(&mut flag).as_str() {
                f if f.len() > 1 && ["filter", "include"].iter().any(|n| n.starts_with(f)) => filters.push(arg.clone()),
                f if f.len() > 1 && ["exclude", "erroraction", "ea", "depth", "attributes"].iter().any(|n| n.starts_with(f)) => {}
                _ if from.is_empty() => from.push(arg.clone()),
                // `gci klasör *.tmp`: ikinci sıradaki değer süzgeçtir; virgüllü yol listesi de buraya düşer.
                _ if arg.contains(['*', '?']) => filters.push(arg.clone()),
                _ => from.push(arg.clone()),
            }
        }
        if !input.is_empty() {
            from = input.to_vec();
        }
        if from.is_empty() {
            from.push(".".into());
        }
        let deep = args.iter().any(|a| param_name(a).is_some_and(|p| "recurse".starts_with(&p)));
        from.iter().flat_map(|folder| {
            let inside = |what: &str| format!("{}\\{what}", folder.trim_end_matches(['\\', '/']));
            if folder.contains(['*', '?']) {
                return vec![folder.clone()];
            }
            // Kökten ya da sistemden aşağı süzerek toplamak, süzgeç dar olsa da bütün makineyi kapsar.
            let broad = deep && Place::parse(folder, self.cwd.as_ref()).is_broad();
            if filters.is_empty() || broad { vec![inside("*")] } else { filters.iter().map(|f| inside(f)).collect() }
        }).take(MAX_VALUES).collect()
    }

    /// `Start-Process x -ArgumentList '...'` ve `npx x ...`: ilk değer programdır.
    pub(in super::super) fn started(&mut self, args: &[String]) {
        let skip = |a: &&String| !is_flag(a);
        let Some(at) = args.iter().position(|a| skip(&a) && !a.is_empty()) else { return };
        let own = ["filepath", "argumentlist", "workingdirectory", "verb", "windowstyle", "wait", "passthru", "nonewwindow"];
        let is_own = |a: &String| !a.contains(' ') && param_name(a).is_some_and(|p| p.len() > 1 && own.iter().any(|o| o.starts_with(&p)));
        let rest = args[at + 1..].iter().filter(|a| !is_own(a)).flat_map(|a| a.split_whitespace().map(|w| w.trim_matches('"').to_string())).collect();
        let program = args[at].clone();
        self.nested(|shell| shell.invoke(&program, rest, &Value::new()));
    }

    /// Komut satırı taşıyan argümanlar: her biri ve bütünü komut olarak okunur.
    pub(in super::super) fn lines(&mut self, args: &[String]) {
        for line in args.iter().filter(|a| a.contains(' ')) {
            self.cmd(line);
            self.script(line);
        }
    }

    pub(in super::super) fn nested_powershell(&mut self, args: &[String], input: &Value) {
        let mut at = 0;
        while let Some(arg) = args.get(at) {
            let flag = arg.strip_prefix(['-', '/']).map(|f| lower(f.split([':', '=']).next().unwrap_or(f)));
            match flag.as_deref() {
                Some(f) if !f.is_empty() && ("encodedcommand".starts_with(f) || f == "ec") => {
                    self.refuse("Güvenlik guard: şifrelenmiş PowerShell (-EncodedCommand/-enc) çalıştırması engellendi.");
                    return;
                }
                Some(f) if !f.is_empty() && "command".starts_with(f) => {
                    self.script(&args[at + 1..].join(" "));
                    return;
                }
                Some(f) if !f.is_empty() && "file".starts_with(f) => return,
                Some("") => {
                    for line in input.clone() {
                        self.script(&line);
                    }
                    return;
                }
                Some(f) if ["executionpolicy", "ep", "windowstyle", "version", "workingdirectory", "wd", "outputformat", "inputformat", "configurationname", "settingsfile"].iter().any(|p| p.starts_with(f)) => at += 2,
                Some(_) => at += 1,
                None => {
                    self.script(&args[at..].join(" "));
                    return;
                }
            }
        }
        for line in input.clone() {
            self.script(&line);
        }
    }

    pub(in super::super) fn cmd_line(&mut self, args: &[String]) {
        let Some(at) = args.iter().position(|a| a.starts_with(['/', '-']) && a[1..].to_ascii_lowercase().starts_with(['c', 'k', 'r'])) else { return };
        let glued = &args[at][2..];
        let line = std::iter::once(glued).chain(args[at + 1..].iter().map(String::as_str)).collect::<Vec<_>>().join(" ");
        self.cmd(&line);
    }

    /// cmd sözdizimi: `^` kaçışı, `%ad%` ve `!ad!` değişkenleri, `&` ile zincir.
    pub fn cmd(&mut self, line: &str) {
        let mut vars: HashMap<String, String> = HashMap::new();
        self.nested(|shell| {
            for part in cmd_parts(line) {
                let mut words = cmd_words(&cmd_expand(&part, &vars)).into_iter().peekable();
                // `if exist x rd ...`, `for %i in (...) do rd ...`
                while let Some(word) = words.peek().map(|w| lower(w.trim_start_matches(['@', '(']))) {
                    match word.as_str() {
                        "if" => {
                            words.next();
                            let tests: HashSet<&str> = HashSet::from(["/i", "not"]);
                            while words.peek().is_some_and(|w| tests.contains(lower(w).as_str())) {
                                words.next();
                            }
                            let skip = if words.peek().is_some_and(|w| matches!(lower(w).as_str(), "exist" | "defined" | "errorlevel")) { 2 } else { 1 };
                            words.by_ref().take(skip).for_each(drop);
                        }
                        "for" => {
                            let head: Vec<String> = words.by_ref().take_while(|w| !w.eq_ignore_ascii_case("do")).collect();
                            let name = head.iter().find(|w| w.len() >= 2 && w.starts_with('%')).cloned().unwrap_or_default();
                            let set: Vec<String> = head.iter().skip_while(|w| !w.starts_with('(')).map(|w| w.trim_matches(['(', ')']).to_string()).filter(|w| !w.is_empty()).collect();
                            // `%%i` toplu iş dosyasında, `%~fi` yol biçiminde aynı değişkendir.
                            let letter = name.trim_start_matches('%').to_string();
                            let body: Vec<String> = words.by_ref().collect();
                            let spelled = |w: &str| w.replace("%%", "%").replace(&format!("%{letter}"), "\u{4}").replace(&format!("%~f{letter}"), "\u{4}").replace(&format!("%~{letter}"), "\u{4}");
                            words = set.iter().take(1).flat_map(|v| body.iter().map(|w| spelled(w).replace('\u{4}', v)).collect::<Vec<_>>()).collect::<Vec<_>>().into_iter().peekable();
                            for v in set.iter().skip(1).take(MAX_VALUES) {
                                let line = body.iter().map(|w| format!("\"{}\"", spelled(w).replace('\u{4}', v))).collect::<Vec<_>>().join(" ");
                                shell.cmd(&line);
                            }
                            if set.is_empty() {
                                words = body.into_iter().collect::<Vec<_>>().into_iter().peekable();
                            }
                        }
                        "else" | "call" => drop(words.next()),
                        _ => break,
                    }
                }
                let Some(first) = words.next() else { continue };
                let first = first.trim_start_matches(['@', '(']).to_string();
                let mut args: Vec<String> = words.collect();
                // `rd/s/q C:\x`
                let name = match first.find('/').filter(|at| *at > 0 && !first.contains(['\\', ':'])) {
                    Some(at) => {
                        args.splice(0..0, first[at..].split_inclusive(|_| false).flat_map(|f| f.split('/')).filter(|f| !f.is_empty()).map(|f| format!("/{f}")));
                        first[..at].to_string()
                    }
                    None => first,
                };
                if name.eq_ignore_ascii_case("set") {
                    if let Some((key, value)) = args.join(" ").split_once('=') {
                        vars.insert(lower(key.trim_start_matches('"')), value.trim_end_matches('"').to_string());
                    }
                    continue;
                }
                if name.eq_ignore_ascii_case("start") {
                    // İlk tırnaklı değer pencere başlığıdır.
                    shell.started(&args);
                    continue;
                }
                let name = if name.eq_ignore_ascii_case("echo") { "write-output".to_string() } else { name };
                shell.invoke(&name, args, &Value::new());
            }
        });
    }
}

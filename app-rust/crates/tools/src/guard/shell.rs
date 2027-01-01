//! PowerShell ve cmd metnini çalıştırmadan okur: takma adları, değişkenleri, metin birleştirmelerini, borularla akan
//! yolları ve iç içe kabukları çözüp çalışacak komutları tek tek çıkarır. Bilinemeyen parça `UNKNOWN` ile işaretlenir.
//!
//! `tree-sitter-powershell` 0.26.6 denendi: en sık yazılan `$env:USERPROFILE\klasör` biçimini okuyamadığı için alınmadı.

use super::paths::{home, Place};
use std::collections::{HashMap, HashSet};

/// Değeri çalışmadan bilinemeyen parça.
pub const UNKNOWN: char = '\u{1}';
/// Bilinmeyen parça metin işlemiyle üretildi (`-join`, `[char]`, `+`).
pub const BUILT: char = '\u{2}';
/// Değer bir betik bloğudur; ardından bloğun metni gelir.
const BLOCK: char = '\u{3}';

const MAX_DEPTH: usize = 24;
const MAX_STEPS: usize = 20_000;
const MAX_VALUES: usize = 16;

/// Bir ifadenin olası değerleri.
pub type Value = Vec<String>;

/// Çalıştırılacak tek komut ya da yöntem çağrısı (`.delete`, `[io.file]::delete`).
#[derive(Clone, Debug, Default)]
pub struct Call {
    /// Küçük harfli, takma adı çözülmüş, klasörü ve uzantısı atılmış ad.
    pub name: String,
    pub args: Vec<String>,
    /// Borudan gelen değerler ya da yöntemin çağrıldığı nesne.
    pub input: Value,
    pub cwd: Option<Place>,
}

impl Call {
    /// Bayrak olmayan değerler.
    pub fn values(&self) -> impl Iterator<Item = &String> {
        self.args.iter().filter(|a| !is_flag(a))
    }

    /// PowerShell'in kısaltma kuralıyla bayrak: `-rec`, `-Recurse`. `min` kabul edilen en kısa uzunluktur.
    pub fn has_param(&self, name: &str, min: usize) -> bool {
        self.args.iter().any(|a| param_name(a).is_some_and(|p| p.len() >= min && name.starts_with(&p)))
    }

    pub fn has_switch(&self, names: &[&str]) -> bool {
        self.args.iter().any(|a| names.iter().any(|n| a.eq_ignore_ascii_case(n)))
    }

    pub fn text(&self) -> String {
        std::iter::once(self.name.as_str()).chain(self.args.iter().map(String::as_str)).collect::<Vec<_>>().join(" ")
    }
}

pub fn is_flag(arg: &str) -> bool {
    arg.starts_with('-') && arg.len() > 1 || (arg.len() <= 12 && arg.strip_prefix('/').is_some_and(|f| f.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '?') && !f.contains(['/', '\\'])))
}

/// `-Path` → `path`, `-enc:x` → `enc`.
fn param_name(arg: &str) -> Option<String> {
    let name: String = arg.strip_prefix('-')?.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
    (!name.is_empty()).then(|| name.to_ascii_lowercase())
}

/// Küçük harf; `İ` da `i` olur.
pub fn lower(text: &str) -> String {
    text.chars().flat_map(char::to_lowercase).filter(|c| *c != '\u{307}').collect()
}

const ALIASES: &[(&str, &[&str])] = &[
    ("remove-item", &["ri", "rm", "rmdir", "del", "erase", "rd"]),
    ("move-item", &["mi", "mv", "move"]),
    ("rename-item", &["rni", "ren", "rename"]),
    ("copy-item", &["cpi", "cp", "copy"]),
    ("clear-content", &["clc"]),
    ("set-content", &["sc"]),
    ("get-childitem", &["gci", "ls", "dir"]),
    ("get-item", &["gi"]),
    ("get-content", &["gc", "cat", "type"]),
    ("resolve-path", &["rvpa"]),
    ("convert-path", &["cvpa"]),
    ("get-command", &["gcm"]),
    ("get-alias", &["gal"]),
    ("set-alias", &["sal", "nal", "new-alias"]),
    ("set-variable", &["sv", "set", "nv", "new-variable"]),
    ("get-variable", &["gv"]),
    ("set-location", &["cd", "chdir", "sl", "push-location", "pushd"]),
    ("foreach-object", &["%", "foreach"]),
    ("where-object", &["?", "where"]),
    ("write-output", &["echo", "write"]),
    ("invoke-expression", &["iex"]),
    ("invoke-command", &["icm"]),
    ("start-process", &["saps", "start"]),
    ("stop-process", &["spps", "kill"]),
    ("get-process", &["gps", "ps"]),
    ("invoke-item", &["ii"]),
    ("invoke-cimmethod", &["icim", "iwmi", "invoke-wmimethod"]),
    ("get-ciminstance", &["gcim", "gwmi", "get-wmiobject"]),
    ("remove-ciminstance", &["rcim", "rwmi", "remove-wmiobject"]),
    ("remove-itemproperty", &["rp"]),
    ("select-string", &["sls"]),
    ("powershell", &["pwsh"]),
    ("python", &["python3", "py", "pythonw"]),
];

/// Yazdıkları metni çalıştırmayan, yalnızca gösteren komutlar.
pub const PRINTERS: &[&str] = &["write-output", "write-host", "write-verbose", "write-warning", "write-error", "write-information", "git", "get-help", "help", "man"];

/// Boruda gelen nesneleri olduğu gibi geçirenler.
const PASS_THROUGH: &[&str] = &["where-object", "select-object", "select", "sort-object", "sort", "tee-object", "tee"];

/// Betiği okuyup her komutu `on_call`'a verir; ilk ret nedeni `refusal`'da kalır.
pub struct Shell<'a> {
    on_call: &'a mut dyn FnMut(&Call) -> Result<(), String>,
    pub refusal: Option<String>,
    vars: HashMap<String, Value>,
    functions: HashMap<String, (Vec<String>, String)>,
    aliases: HashMap<String, String>,
    cwd: Option<Place>,
    /// Koşullu dal ya da döngü içindeyiz: atama eski değeri silmez, olasılık ekler.
    branches: usize,
    depth: usize,
    steps: usize,
}

struct Text {
    chars: Vec<char>,
    at: usize,
}

impl Text {
    fn new(text: &str) -> Self {
        Self { chars: text.chars().collect(), at: 0 }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn ahead(&self, n: usize) -> Option<char> {
        self.chars.get(self.at + n).copied()
    }

    fn next(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.at += 1;
        Some(c)
    }

    fn eat(&mut self, text: &str) -> bool {
        let found = text.chars().enumerate().all(|(i, c)| self.ahead(i) == Some(c));
        if found {
            self.at += text.chars().count();
        }
        found
    }

    fn take_while(&mut self, ok: impl Fn(char) -> bool) -> String {
        let start = self.at;
        while self.peek().is_some_and(&ok) {
            self.at += 1;
        }
        self.chars[start..self.at].iter().collect()
    }

    /// Boşluk, satır devamı ve yorum; `lines` ise satır sonlarını da atlar.
    fn skip_space(&mut self, lines: bool) {
        loop {
            match self.peek() {
                Some('\n') if !lines => return,
                Some(c) if c.is_whitespace() => self.at += 1,
                Some('`') if self.ahead(1) == Some('\r') && self.ahead(2) == Some('\n') => self.at += 3,
                Some('`') if self.ahead(1) == Some('\n') => self.at += 2,
                Some('#') => {
                    self.take_while(|c| c != '\n');
                }
                Some('<') if self.ahead(1) == Some('#') => {
                    while self.at < self.chars.len() && !self.eat("#>") {
                        self.at += 1;
                    }
                }
                _ => return,
            }
        }
    }

    /// Açılış ayracında durur; içindeki metni döner ve kapanışın ardına geçer.
    fn bracketed(&mut self) -> String {
        let start = self.at + 1;
        let mut open = Vec::new();
        while let Some(c) = self.peek() {
            match c {
                '(' | '{' | '[' => open.push(c),
                ')' | '}' | ']' => {
                    open.pop();
                    if open.is_empty() {
                        self.at += 1;
                        return self.chars[start..self.at - 1].iter().collect();
                    }
                }
                '\'' | '"' => {
                    self.quoted();
                    continue;
                }
                '`' => self.at += 1,
                '#' if self.at > start && self.chars[self.at - 1].is_whitespace() => {
                    self.take_while(|c| c != '\n');
                    continue;
                }
                _ => {}
            }
            self.at += 1;
        }
        self.at = self.chars.len();
        self.chars[start.min(self.at)..].iter().collect()
    }

    /// Tırnaklı metnin içi, kaçışları çözülmeden; ikiz tırnak teke iner.
    fn quoted(&mut self) -> String {
        let Some(quote) = self.next() else { return String::new() };
        let mut out = String::new();
        while let Some(c) = self.next() {
            if c == quote {
                if self.peek() != Some(quote) {
                    break;
                }
                self.at += 1;
                // Genişletilen metinde ters tırnakla korunur ki sonraki adım onu kapanış sanmasın.
                if quote == '"' {
                    out.push('`');
                }
            } else if c == '`' && quote == '"' {
                out.push(c);
                out.extend(self.next());
                continue;
            } else if c == '$' && quote == '"' && self.peek() == Some('(') {
                out.push_str("$(");
                out.push_str(&self.bracketed());
                out.push(')');
                continue;
            }
            out.push(c);
        }
        out
    }

    /// `@'...'@` ve `@"..."@`.
    fn here_string(&mut self) -> (String, bool) {
        let quote = self.ahead(1).unwrap_or('\'');
        self.at += 2;
        self.take_while(|c| c != '\n');
        self.at += 1;
        let close = format!("\n{quote}@");
        let start = self.at.min(self.chars.len());
        // Boş metnin kapanışı hemen ilk satırdadır.
        self.at = start.saturating_sub(1);
        while self.at < self.chars.len() {
            let end = self.at;
            if self.eat(&close) {
                return (self.chars[start.min(end.max(start))..end.max(start)].iter().collect(), quote == '"');
            }
            self.at += 1;
        }
        (self.chars[start..].iter().collect(), quote == '"')
    }
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Her birleşimi üretir; sayı sınırlıdır.
fn concat(left: &[String], right: &[String]) -> Value {
    let empty = [String::new()];
    let (left, right) = (if left.is_empty() { &empty } else { left }, if right.is_empty() { &empty } else { right });
    left.iter().flat_map(|l| right.iter().map(move |r| format!("{l}{r}"))).take(MAX_VALUES).collect()
}

fn unknown() -> Value {
    vec![UNKNOWN.to_string()]
}

/// Metin işleminin sonucu; bir parçası bilinmiyorsa öyle işaretlenir.
fn built(mut values: Value) -> Value {
    for v in &mut values {
        if v.contains(UNKNOWN) && !v.contains(BUILT) {
            v.push(BUILT);
        }
    }
    values
}

impl<'a> Shell<'a> {
    pub fn new(on_call: &'a mut dyn FnMut(&Call) -> Result<(), String>) -> Self {
        Self { on_call, refusal: None, vars: HashMap::new(), functions: HashMap::new(), aliases: HashMap::new(), cwd: None, branches: 0, depth: 0, steps: 0 }
    }

    pub fn refuse(&mut self, why: &str) {
        self.refusal.get_or_insert_with(|| why.to_string());
    }

    /// Betiğin ürettiği değerler.
    pub fn script(&mut self, source: &str) -> Value {
        self.nested(|shell| {
            let mut text = Text::new(source);
            let mut out = Value::new();
            while shell.refusal.is_none() {
                text.skip_space(true);
                match text.peek() {
                    None => break,
                    Some(';' | '}' | ')' | '&' | '|' | ',' | ']') if !(text.peek() == Some('&') && text.ahead(1).is_some_and(|c| c != '&')) => text.at += 1,
                    Some(_) => {
                        let before = text.at;
                        out = shell.statement(&mut text);
                        if text.at == before {
                            text.at += 1;
                        }
                    }
                }
            }
            out
        })
    }

    fn nested<T: Default>(&mut self, work: impl FnOnce(&mut Self) -> T) -> T {
        self.steps += 1;
        if self.depth >= MAX_DEPTH || self.steps > MAX_STEPS {
            self.refuse("Güvenlik guard: komut denetlenemeyecek kadar iç içe; daha basit yaz.");
            return T::default();
        }
        self.depth += 1;
        let out = work(self);
        self.depth -= 1;
        out
    }

    fn statement(&mut self, text: &mut Text) -> Value {
        if text.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
            let start = text.at;
            let word = text.take_while(|c| c.is_ascii_alphanumeric()).to_ascii_lowercase();
            let ends = !text.peek().is_some_and(|c| is_word(c) || matches!(c, '-' | '.' | '\\' | ':' | '/'));
            if ends && self.keyword(&word, text) {
                return Value::new();
            }
            text.at = start;
        }
        self.pipeline(text)
    }

    /// Denetim yapıları: parantezleri de gövdeleri de okunur, hangi dalın çalışacağı varsayılmaz.
    fn keyword(&mut self, word: &str, text: &mut Text) -> bool {
        match word {
            "return" | "throw" | "exit" => {
                text.skip_space(false);
                self.pipeline(text);
            }
            "function" | "filter" => {
                text.skip_space(false);
                let name = lower(&text.take_while(|c| is_word(c) || matches!(c, '-' | ':')));
                text.skip_space(true);
                let params = if text.peek() == Some('(') { text.bracketed() } else { String::new() };
                text.skip_space(true);
                if text.peek() == Some('{') {
                    let body = text.bracketed();
                    self.functions.insert(name.rsplit(':').next().unwrap_or_default().to_string(), (variables_in(&params), body));
                }
            }
            "param" => {
                text.skip_space(true);
                if text.peek() == Some('(') {
                    let passed = self.vars.get("_").cloned().unwrap_or_else(unknown);
                    for name in variables_in(&text.bracketed()) {
                        self.vars.entry(name).or_insert_with(|| passed.clone());
                    }
                }
            }
            "if" | "elseif" | "else" | "while" | "until" | "do" | "for" | "foreach" | "switch" | "try" | "catch" | "finally" | "trap" | "begin" | "process" | "end" => {
                // `foreach` ve `switch` dışındaki parantezler ayrı birer betiktir.
                let mut seen = false;
                self.branches += 1;
                loop {
                    let before = text.at;
                    text.skip_space(true);
                    match text.peek() {
                        Some('(') if !seen => {
                            let inner = text.bracketed();
                            self.condition(word, &inner);
                        }
                        Some('[') if word == "catch" || word == "trap" => drop(text.bracketed()),
                        Some('{') if !seen => {
                            let body = text.bracketed();
                            if word == "switch" {
                                // `değer { gövde }` çiftleri: gövdeler blok olarak okunur.
                                let mut cases = Text::new(&body);
                                while cases.at < cases.chars.len() {
                                    match cases.peek() {
                                        Some('{') => {
                                            let case = cases.bracketed();
                                            self.script(&case);
                                        }
                                        Some('\'' | '"') => drop(cases.quoted()),
                                        _ => cases.at += 1,
                                    }
                                }
                            } else {
                                // Döngü ikinci turda ilk turun değişkenleriyle çalışır.
                                let turns = if matches!(word, "while" | "do" | "for" | "foreach") { 2 } else { 1 };
                                for _ in 0..turns {
                                    self.script(&body);
                                }
                            }
                            seen = true;
                        }
                        _ => {
                            text.at = before;
                            break;
                        }
                    }
                }
                self.branches -= 1;
                // Anahtar sözcük değilmiş: `process x`, `end` gibi bir komut adı.
                if !seen && matches!(word, "process" | "begin" | "end" | "trap" | "do" | "try") {
                    return false;
                }
            }
            _ => return false,
        }
        true
    }

    fn condition(&mut self, word: &str, inner: &str) {
        if word == "foreach" {
            let mut text = Text::new(inner);
            text.skip_space(true);
            if text.eat("$") {
                let name = lower(&text.take_while(is_word));
                text.skip_space(true);
                if text.eat("in") {
                    let rest: String = text.chars[text.at..].iter().collect();
                    let items = self.script(&rest);
                    self.vars.insert(name, if items.is_empty() { unknown() } else { items });
                    return;
                }
            }
        }
        self.script(inner);
    }

    fn pipeline(&mut self, text: &mut Text) -> Value {
        let mut flowing = Value::new();
        loop {
            text.skip_space(false);
            flowing = self.element(text, flowing);
            text.skip_space(false);
            if text.peek() == Some('|') && text.ahead(1) != Some('|') {
                text.at += 1;
                text.skip_space(true);
                continue;
            }
            break;
        }
        flowing
    }

    fn element(&mut self, text: &mut Text, input: Value) -> Value {
        match text.peek() {
            None => input,
            Some('&') => {
                text.at += 1;
                text.skip_space(false);
                self.invoked(text, input)
            }
            Some('.') if text.ahead(1).is_some_and(|c| c.is_whitespace() || matches!(c, '$' | '(' | '{' | '\'' | '"')) => {
                text.at += 1;
                text.skip_space(false);
                self.invoked(text, input)
            }
            Some('$' | '(' | '@' | '\'' | '"' | '[' | '{' | '!') => self.assignment_or_expression(text),
            Some('-') if text.ahead(1).is_some_and(|c| c.is_ascii_alphabetic()) => self.expression(text),
            Some(c) if c.is_ascii_digit() && !self.digit_starts_command(text) => self.expression(text),
            Some(_) => {
                let name = self.bare_word(text, true);
                self.command(&name, text, input)
            }
        }
    }

    /// `7z a x` gibi rakamla başlayan program adları.
    fn digit_starts_command(&self, text: &Text) -> bool {
        text.chars[text.at..].iter().take_while(|c| !c.is_whitespace() && !matches!(c, '|' | ';' | ')' | '}')).any(|c| c.is_alphabetic())
    }

    /// `& ad`, `. ad`: ad bir ifade ya da düz sözcüktür.
    fn invoked(&mut self, text: &mut Text, input: Value) -> Value {
        let name = match text.peek() {
            Some('$' | '(' | '@' | '\'' | '"' | '{') => self.argument(text),
            _ => self.bare_word(text, true),
        };
        self.command(&name, text, input)
    }

    fn assignment_or_expression(&mut self, text: &mut Text) -> Value {
        let start = text.at;
        // `[int]$x = ...` ve `$a, $b = ...`
        let mut names = Vec::new();
        let mut is_block = false;
        loop {
            text.skip_space(false);
            while text.peek() == Some('[') {
                is_block |= lower(&text.bracketed()).ends_with("scriptblock");
                text.skip_space(false);
            }
            if !text.eat("$") {
                break;
            }
            let name = variable_name(text);
            // `$x.a = ...`, `$x[0] = ...`
            while matches!(text.peek(), Some('.' | '[')) && !name.is_empty() {
                if text.peek() == Some('[') {
                    text.bracketed();
                } else {
                    text.at += 1;
                    text.take_while(is_word);
                }
            }
            names.push(name);
            text.skip_space(false);
            if !text.eat(",") {
                break;
            }
        }
        let append = ["+=", "??=", "-=", "*=", "/="].iter().any(|op| text.eat(op));
        if !names.is_empty() && (append || (text.peek() == Some('=') && text.ahead(1) != Some('='))) {
            if !append {
                text.at += 1;
            }
            text.skip_space(true);
            let value = self.statement(text);
            let mut value = if value.is_empty() { vec![String::new()] } else { value };
            if is_block {
                value.iter_mut().filter(|v| !v.starts_with(BLOCK)).for_each(|v| v.insert(0, BLOCK));
            }
            for name in names {
                let old = self.vars.get(&name).cloned().unwrap_or_default();
                let mut new = if append { built(concat(&old, &value)) } else { value.clone() };
                if self.branches > 0 || append {
                    new.extend(old);
                    new.truncate(MAX_VALUES);
                }
                self.vars.insert(name, new);
            }
            return Value::new();
        }
        text.at = start;
        self.expression(text)
    }

    fn expression(&mut self, text: &mut Text) -> Value {
        let mut left = self.list(text);
        loop {
            let before = text.at;
            text.skip_space(false);
            let op = match text.peek() {
                Some('-') if text.ahead(1).is_some_and(|c| c.is_ascii_alphabetic()) => {
                    text.at += 1;
                    lower(&text.take_while(|c| c.is_ascii_alphabetic()))
                }
                Some(c @ ('+' | '-' | '*' | '/' | '%')) => {
                    text.at += 1;
                    c.to_string()
                }
                Some('.') if text.ahead(1) == Some('.') => {
                    text.at += 2;
                    "..".into()
                }
                _ => {
                    text.at = before;
                    return left;
                }
            };
            text.skip_space(true);
            let right = self.list(text);
            left = self.binary(&op, left, right);
        }
    }

    fn binary(&mut self, op: &str, left: Value, right: Value) -> Value {
        match op {
            "+" => built(concat(&left, &right)),
            "f" => built(left.iter().map(|format| {
                let filled = right.iter().enumerate().fold(format.clone(), |text, (i, v)| text.replace(&format!("{{{i}}}"), v));
                if filled.contains('{') && right.iter().any(|v| v.contains(UNKNOWN)) { format!("{filled}{UNKNOWN}") } else { filled }
            }).collect()),
            "join" => built(vec![left.join(right.first().map_or("", String::as_str))]),
            "replace" | "creplace" | "ireplace" => {
                let (from, to) = (right.first().cloned().unwrap_or_default(), right.get(1).cloned().unwrap_or_default());
                if from.contains(['\\', '[', '(', '.', '*', '+', '?', '|', '^', '$', UNKNOWN]) {
                    return left.iter().map(|_| format!("{UNKNOWN}{BUILT}")).collect();
                }
                built(left.iter().map(|v| replace_ignoring_case(v, &from, &to)).collect())
            }
            "split" | "csplit" | "isplit" => {
                let by = right.first().map_or(" ", String::as_str);
                built(left.iter().flat_map(|v| if by.is_empty() { vec![v.clone()] } else { v.split(by).map(String::from).collect() }).take(64).collect())
            }
            "as" | "is" => left,
            ".." => match (left.first().and_then(|v| v.parse::<i64>().ok()), right.first().and_then(|v| v.parse::<i64>().ok())) {
                (Some(a), Some(b)) if (a - b).abs() <= 64 => if a <= b { (a..=b).map(|n| n.to_string()).collect() } else { (b..=a).rev().map(|n| n.to_string()).collect() },
                _ => unknown(),
            },
            // Karşılaştırma ve hesap sonucu bir ad ya da yol değildir.
            _ => unknown(),
        }
    }

    fn list(&mut self, text: &mut Text) -> Value {
        let mut out = self.unary(text);
        loop {
            let before = text.at;
            text.skip_space(false);
            if !text.eat(",") {
                text.at = before;
                return out;
            }
            text.skip_space(true);
            out.extend(self.unary(text));
        }
    }

    fn unary(&mut self, text: &mut Text) -> Value {
        text.skip_space(false);
        match text.peek() {
            Some('!') => {
                text.at += 1;
                self.unary(text);
                unknown()
            }
            Some('-') if text.ahead(1).is_some_and(|c| c.is_ascii_alphabetic()) => {
                text.at += 1;
                let op = lower(&text.take_while(|c| c.is_ascii_alphabetic()));
                text.skip_space(true);
                let value = self.list(text);
                match op.as_str() {
                    "join" => built(vec![value.concat()]),
                    "split" => value.iter().flat_map(|v| v.split_whitespace().map(String::from)).collect(),
                    _ => unknown(),
                }
            }
            Some('+' | '-') => {
                text.take_while(|c| matches!(c, '+' | '-'));
                self.unary(text)
            }
            _ => {
                let value = self.primary(text);
                self.postfix(value, text)
            }
        }
    }

    fn primary(&mut self, text: &mut Text) -> Value {
        match text.peek() {
            Some('$') => self.variable(text),
            Some('\'') => vec![text.quoted()],
            Some('"') => {
                let inner = text.quoted();
                self.expand(&inner)
            }
            Some('(') => {
                let inner = text.bracketed();
                self.script(&inner)
            }
            Some('{') => vec![format!("{BLOCK}{}", text.bracketed())],
            Some('@') => match text.ahead(1) {
                Some('\'' | '"') => {
                    let (body, expands) = text.here_string();
                    if expands { self.expand(&body) } else { vec![body] }
                }
                Some('(') => {
                    text.at += 1;
                    let inner = text.bracketed();
                    self.script(&inner)
                }
                Some('{') => {
                    text.at += 1;
                    let inner = text.bracketed();
                    self.table(&inner)
                }
                _ => {
                    // `@degisken`: toplu parametre.
                    text.at += 1;
                    let name = lower(&text.take_while(is_word));
                    self.vars.get(&name).cloned().unwrap_or_else(unknown)
                }
            },
            Some('[') => self.typed(text),
            Some(c) if c.is_ascii_digit() || c == '.' => {
                let digits = text.take_while(|c| c.is_ascii_alphanumeric() || c == '.');
                vec![digits.parse::<i64>().map(|n| n.to_string()).unwrap_or_else(|_| {
                    i64::from_str_radix(digits.trim_start_matches("0x").trim_start_matches("0X"), 16).ok().filter(|_| digits.to_ascii_lowercase().starts_with("0x")).map_or(digits.clone(), |n| n.to_string())
                })]
            }
            _ => Value::new(),
        }
    }

    /// `@{ Ad = değer }`: toplu parametre olarak verilebildiği için `-Ad değer` sırasıyla döner.
    fn table(&mut self, inner: &str) -> Value {
        let mut text = Text::new(inner);
        let mut out = Value::new();
        while text.at < text.chars.len() {
            text.skip_space(true);
            let key = text.take_while(|c| c != '=');
            if !text.eat("=") {
                break;
            }
            text.skip_space(true);
            let key = key.trim().trim_matches(['"', '\'']);
            if key.len() > 1 && key.chars().all(|c| c.is_ascii_alphanumeric()) {
                out.push(format!("-{key}"));
            }
            out.extend(self.statement(&mut text));
            text.take_while(|c| matches!(c, ';' | '\n' | '\r') || c.is_whitespace());
        }
        out.truncate(4 * MAX_VALUES);
        out
    }

    /// `[tür]::Yöntem(...)` ya da `[tür]değer`.
    fn typed(&mut self, text: &mut Text) -> Value {
        let kind = lower(&text.bracketed()).replace("system.", "");
        text.skip_space(false);
        if text.eat("::") {
            let member = lower(&text.take_while(is_word));
            if text.peek() != Some('(') {
                return unknown();
            }
            let inner = text.bracketed();
            let args = self.script(&inner);
            return self.static_method(&kind, &member, args);
        }
        if !text.peek().is_some_and(|c| matches!(c, '$' | '\'' | '"' | '(' | '@' | '[' | '-') || c.is_ascii_digit()) {
            return unknown();
        }
        let value = self.unary(text);
        match kind.as_str() {
            "char" | "char[]" => built(value.iter().flat_map(|v| match v.parse::<u32>().ok().and_then(char::from_u32) {
                Some(c) => vec![c.to_string()],
                None if v.contains(UNKNOWN) => unknown(),
                None => v.chars().map(String::from).collect(),
            }).collect()),
            // Betik bloğuna çevrilen metin çalıştırılmak içindir.
            "scriptblock" => {
                self.emit("[scriptblock]::create", value, Value::new());
                unknown()
            }
            _ => value,
        }
    }

    fn static_method(&mut self, kind: &str, member: &str, args: Value) -> Value {
        self.emit(&format!("[{kind}]::{member}"), args.clone(), Value::new());
        let first = args.first().cloned().unwrap_or_default();
        match (kind, member) {
            ("string", "join") => built(vec![args[args.len().min(1)..].join(&first)]),
            ("string", "concat") => built(vec![args.concat()]),
            ("string", "format") => self.binary("f", vec![first], args[args.len().min(1)..].to_vec()),
            ("io.path", "combine" | "join") => vec![args.join("\\")],
            ("io.path", "gettemppath") => environment("temp"),
            ("io.path", "getfullpath") => args,
            ("environment", "getenvironmentvariable") => environment(&first),
            ("environment", "expandenvironmentvariables") => args,
            ("environment", "getfolderpath") => special_folder(&first),
            ("diagnostics.process", "getprocessesbyname" | "getprocessbyid") => args,
            ("convert", "tochar") => self.binary("join", first.parse::<u32>().ok().and_then(char::from_u32).map(|c| vec![c.to_string()]).unwrap_or_else(unknown), vec![String::new()]),
            _ => vec![format!("{UNKNOWN}{}", if member.contains("string") || member.contains("char") { BUILT.to_string() } else { String::new() })],
        }
    }

    fn postfix(&mut self, mut value: Value, text: &mut Text) -> Value {
        loop {
            match text.peek() {
                Some('[') => {
                    let inner = text.bracketed();
                    let index = self.script(&inner);
                    value = at_index(&value, &index);
                }
                Some('.') if text.ahead(1).is_some_and(|c| is_word(c) || matches!(c, '\'' | '"' | '$' | '(')) => {
                    text.at += 1;
                    let member = match text.peek() {
                        Some('\'' | '"' | '$' | '(') => self.primary(text).concat(),
                        _ => text.take_while(is_word),
                    };
                    value = self.member(value, &lower(&member), text);
                }
                Some(':') if text.ahead(1) == Some(':') => {
                    text.at += 2;
                    let member = lower(&text.take_while(is_word));
                    value = self.member(value, &member, text);
                }
                _ => return value,
            }
        }
    }

    fn member(&mut self, value: Value, member: &str, text: &mut Text) -> Value {
        if !matches!(text.peek(), Some('(' | '{')) {
            return match member {
                "fullname" | "path" | "source" | "definition" | "value" | "name" | "providerpath" | "literalpath" | "pspath" | "directoryname" | "parent" | "root" => value,
                "length" | "count" => unknown(),
                _ => value.iter().map(|_| UNKNOWN.to_string()).collect(),
            };
        }
        let args = if text.peek() == Some('{') {
            vec![format!("{BLOCK}{}", text.bracketed())]
        } else {
            let inner = text.bracketed();
            self.script(&inner)
        };
        self.emit(&format!(".{member}"), args.clone(), value.clone());
        let arg = |i: usize| args.get(i).cloned().unwrap_or_default();
        let number = |i: usize| arg(i).parse::<usize>().ok();
        let each = |f: &dyn Fn(&str) -> String| built(value.iter().map(|v| f(v)).collect());
        match member {
            "replace" => each(&|v| v.replace(&arg(0), &arg(1))),
            "tolower" | "tolowerinvariant" | "toupper" | "toupperinvariant" | "trim" | "trimstart" | "trimend" | "tostring" | "normalize" => value,
            "insert" => each(&|v| number(0).and_then(|n| Some(format!("{}{}{}", v.get(..n)?, arg(1), v.get(n..)?))).unwrap_or_else(|| UNKNOWN.to_string())),
            "remove" => each(&|v| number(0).and_then(|n| Some(format!("{}{}", v.get(..n)?, number(1).and_then(|len| v.get(n + len..)).unwrap_or("")))).unwrap_or_else(|| UNKNOWN.to_string())),
            "substring" => each(&|v| number(0).and_then(|n| number(1).map_or(v.get(n..), |len| v.get(n..n + len)).map(String::from)).unwrap_or_else(|| UNKNOWN.to_string())),
            "split" => built(value.iter().flat_map(|v| v.split(arg(0).chars().next().unwrap_or(' ')).map(String::from)).take(64).collect()),
            "tochararray" => value.iter().flat_map(|v| v.chars().map(String::from)).take(256).collect(),
            "getenumerator" | "where" => value,
            "foreach" | "invoke" => {
                self.run_block(&args, &value);
                unknown()
            }
            "pad" | "padleft" | "padright" | "getstring" | "readtoend" | "downloadstring" => vec![format!("{UNKNOWN}{BUILT}")],
            _ => unknown(),
        }
    }

    fn variable(&mut self, text: &mut Text) -> Value {
        text.at += 1;
        match text.peek() {
            Some('(') => {
                let inner = text.bracketed();
                self.script(&inner)
            }
            _ => {
                let name = variable_name(text);
                self.lookup(&name)
            }
        }
    }

    fn lookup(&self, name: &str) -> Value {
        let (scope, plain) = name.split_once(':').unwrap_or(("", name));
        if scope == "env" {
            return environment(plain);
        }
        if let Some(value) = self.vars.get(plain) {
            return value.clone();
        }
        match plain {
            "home" => vec![home()],
            "pwd" | "psscriptroot" => vec![".".into()],
            "true" | "false" => vec![plain.into()],
            "null" => vec![String::new()],
            "pshome" => vec![r"C:\Windows\System32\WindowsPowerShell\v1.0".into()],
            "profile" | "error" | "matches" | "host" | "psversiontable" | "pid" | "lastexitcode" | "args" | "input" | "executioncontext" | "stacktrace" | "myinvocation" | "_" | "psitem"
            | "this" | "?" | "iswindows" | "psculture" | "psuiculture" | "foreach" | "switch" | "psboundparameters" | "pscmdlet" | "shellid" => unknown(),
            // Tanımlanmamış değişken boş metindir: `"$klasor\*"` sürücünün kökü olur.
            _ => vec![String::new()],
        }
    }

    /// Çift tırnaklı metin ve düz sözcük: `$ad`, `${ad}`, `$(...)` ve ters tırnak.
    fn expand(&mut self, raw: &str) -> Value {
        let mut text = Text::new(raw);
        let mut out = vec![String::new()];
        let mut plain = String::new();
        while let Some(c) = text.peek() {
            match c {
                '`' => {
                    text.at += 1;
                    match text.next() {
                        Some('n') => plain.push('\n'),
                        Some('r' | 't' | '0' | 'a' | 'b' | 'f' | 'v') => plain.push(' '),
                        Some(other) => plain.push(other),
                        None => {}
                    }
                }
                '$' if text.ahead(1).is_some_and(|c| is_word(c) || matches!(c, '(' | '{' | '?')) => {
                    let value = self.variable(&mut text);
                    let value = if text.chars[text.at - 1] == ')' { vec![value.join(" ")] } else { value };
                    out = concat(&concat(&out, &[std::mem::take(&mut plain)]), &value);
                }
                _ => {
                    plain.push(c);
                    text.at += 1;
                }
            }
        }
        concat(&out, &[plain])
    }

    /// Tırnaksız sözcük: içindeki tırnaklar silinir, değişkenler açılır. Komut adında `"` ile bölme de çözülür.
    fn bare_word(&mut self, text: &mut Text, is_name: bool) -> Value {
        let mut out = vec![String::new()];
        loop {
            match text.peek() {
                Some('\'') => {
                    let part = text.quoted();
                    out = concat(&out, &[part]);
                }
                Some('"') => {
                    let inner = text.quoted();
                    let part = self.expand(&inner);
                    out = concat(&out, &part);
                }
                Some('$') if text.ahead(1).is_some_and(|c| is_word(c) || matches!(c, '(' | '{')) => {
                    let part = self.variable(text);
                    out = concat(&out, &part);
                }
                Some('`') => {
                    text.at += 1;
                    let next = text.next().map(String::from).unwrap_or_default();
                    out = concat(&out, &[next]);
                }
                Some(c) if c.is_whitespace() || matches!(c, ';' | '|' | '&' | ')' | '}' | '<' | '>') || (!is_name && c == ',') || (is_name && c == '(') => return out,
                None => return out,
                Some('{') if is_name => return out,
                Some('(') => return out,
                Some(c) => {
                    text.at += 1;
                    out.iter_mut().for_each(|o| o.push(c));
                }
            }
        }
    }

    /// Komut kipinde tek argüman.
    fn argument(&mut self, text: &mut Text) -> Value {
        match text.peek() {
            Some('$') if text.ahead(1).is_some_and(|c| is_word(c) || matches!(c, '(' | '{' | '?' | '$' | '^')) => {
                let value = self.variable(text);
                let value = self.postfix(value, text);
                // `$env:USERPROFILE\klasor` tek sözcüktür.
                let rest = self.bare_word(text, false);
                concat(&value, &rest)
            }
            Some('(' | '@' | '{' | '\'' | '"') => {
                let value = self.primary(text);
                self.postfix(value, text)
            }
            _ => self.bare_word(text, false),
        }
    }

    fn command(&mut self, name: &Value, text: &mut Text, input: Value) -> Value {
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

    fn emit(&mut self, name: &str, args: Vec<String>, input: Value) {
        if self.refusal.is_some() {
            return;
        }
        let call = Call { name: name.to_string(), args, input, cwd: self.cwd.clone() };
        if let Err(why) = (self.on_call)(&call) {
            self.refuse(&why);
        }
    }

    /// Bloğu `$_` girdiye bağlıyken okur.
    fn run_block(&mut self, blocks: &[String], input: &[String]) -> Value {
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
    fn invoke(&mut self, raw: &str, mut args: Vec<String>, input: &Value) -> Value {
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
            "bash" | "sh" | "wsl" | "zsh" => {
                let script = match args.iter().position(|a| a == "-c" || a == "-lc") {
                    Some(at) => args[at + 1..].join(" "),
                    None if canonical == "wsl" => args.iter().filter(|a| *a != "--" && *a != "-e").cloned().collect::<Vec<_>>().join(" "),
                    None => String::new(),
                };
                self.script(&script);
            }
            // Başka bir aracın çalıştıracağı komut satırı.
            "forfiles" => {
                let old = self.cwd.clone();
                if let Some(at) = args.iter().position(|a| a.eq_ignore_ascii_case("/p")) {
                    self.cwd = args.get(at + 1).map(|p| Place::parse(p, old.as_ref()));
                }
                let each: Vec<String> = args.iter().map(|a| lower(a).replace("@file", "*").replace("@path", "*").replace("@relpath", "*")).collect();
                self.lines(&each);
                self.cwd = old;
            }
            "new-scheduledtaskaction" => {
                self.lines(&args);
                self.script(&args.iter().filter(|a| !["-execute", "-argument", "-workingdirectory"].contains(&lower(a).as_str())).cloned().collect::<Vec<_>>().join(" "));
            }
            // Yazılan betik az sonra çalıştırılacak olabilir; içeriği de komut gibi okunur.
            "set-content" | "add-content" | "out-file" => {
                let texts: Value = args.iter().chain(input).filter(|a| a.contains(' ')).cloned().collect();
                if values().iter().any(|a| [".bat", ".cmd"].iter().any(|e| lower(a).ends_with(e))) {
                    texts.iter().for_each(|t| self.cmd(t));
                } else if values().iter().any(|a| lower(a).ends_with(".ps1")) {
                    texts.iter().for_each(|t| drop(self.script(t)));
                }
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

    /// `Get-ChildItem` çıktısı: klasörün içi, süzgeç verildiyse yalnızca ona uyanlar.
    fn listing(&self, args: &[String], input: &[String]) -> Value {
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
    fn started(&mut self, args: &[String]) {
        let skip = |a: &&String| !is_flag(a);
        let Some(at) = args.iter().position(|a| skip(&a) && !a.is_empty()) else { return };
        let own = ["filepath", "argumentlist", "workingdirectory", "verb", "windowstyle", "wait", "passthru", "nonewwindow"];
        let is_own = |a: &String| !a.contains(' ') && param_name(a).is_some_and(|p| p.len() > 1 && own.iter().any(|o| o.starts_with(&p)));
        let rest = args[at + 1..].iter().filter(|a| !is_own(a)).flat_map(|a| a.split_whitespace().map(|w| w.trim_matches('"').to_string())).collect();
        let program = args[at].clone();
        self.nested(|shell| shell.invoke(&program, rest, &Value::new()));
    }

    /// Komut satırı taşıyan argümanlar: her biri ve bütünü komut olarak okunur.
    fn lines(&mut self, args: &[String]) {
        for line in args.iter().filter(|a| a.contains(' ')) {
            self.cmd(line);
            self.script(line);
        }
    }

    fn nested_powershell(&mut self, args: &[String], input: &Value) {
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

    fn cmd_line(&mut self, args: &[String]) {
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

fn cmd_parts(line: &str) -> Vec<String> {
    let (mut parts, mut part, mut quoted) = (Vec::new(), String::new(), false);
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                quoted = !quoted;
                part.push(c);
            }
            '^' if !quoted => part.extend(chars.next()),
            '&' | '|' | '\n' | '\r' if !quoted => parts.push(std::mem::take(&mut part)),
            _ => part.push(c),
        }
    }
    parts.push(part);
    parts
}

fn cmd_expand(part: &str, vars: &HashMap<String, String>) -> String {
    let mut text = part.to_string();
    for (name, value) in vars {
        for mark in ['%', '!'] {
            text = replace_ignoring_case(&text, &format!("{mark}{name}{mark}"), value);
            // `%ad:~0,2%` gibi parçalama çözülmez.
            while let Some(start) = lower(&text).find(&format!("{mark}{name}:")).filter(|s| text.is_char_boundary(*s)) {
                let end = text[start + 1..].find(mark).map_or(text.len(), |e| start + e + 2);
                text.replace_range(start..end, &format!("{UNKNOWN}{BUILT}"));
            }
        }
    }
    text
}

fn cmd_words(part: &str) -> Vec<String> {
    let (mut words, mut word, mut quoted, mut any) = (Vec::new(), String::new(), false, false);
    for c in part.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if !quoted && (c.is_whitespace() || matches!(c, ',' | ';')) => {
                if any || !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
                any = false;
            }
            _ => word.push(c),
        }
    }
    if any || !word.is_empty() {
        words.push(word);
    }
    words
}

fn variables_in(text: &str) -> Vec<String> {
    let mut text = Text::new(text);
    let mut names = Vec::new();
    while text.at < text.chars.len() {
        if text.eat("$") {
            names.push(variable_name(&mut text));
        } else {
            text.at += 1;
        }
    }
    names.retain(|n| !n.is_empty() && !matches!(n.as_str(), "true" | "false" | "null"));
    names
}

/// `$`'ın ardındaki ad, kapsamı atılmış: `script:x` → `x`, `env:PATH` → `env:path`.
fn variable_name(text: &mut Text) -> String {
    let raw = if text.peek() == Some('{') {
        text.bracketed().replace('`', "")
    } else {
        let mut name = text.take_while(is_word);
        if name.is_empty() {
            name = text.next().map(String::from).unwrap_or_default();
        } else if text.peek() == Some(':') && text.ahead(1).is_some_and(is_word) {
            text.at += 1;
            name = format!("{name}:{}", text.take_while(is_word));
        }
        name
    };
    let raw = lower(&raw);
    match raw.split_once(':') {
        Some(("env", _)) => raw,
        Some((_, name)) => name.to_string(),
        None => raw,
    }
}

/// `C:\x\Foo.EXE` → `foo`.
pub fn command_name(raw: &str) -> String {
    let low = lower(raw.trim());
    let base = low.rsplit(['\\', '/']).next().unwrap_or(&low);
    [".exe", ".com", ".cmd", ".bat"].iter().find_map(|ext| base.strip_suffix(ext)).unwrap_or(base).to_string()
}

fn replace_ignoring_case(text: &str, from: &str, to: &str) -> String {
    if from.is_empty() || !from.is_ascii() {
        return text.replace(from, to);
    }
    let low = text.to_ascii_lowercase();
    let (mut out, mut at) = (String::new(), 0);
    for (start, hit) in low.match_indices(&from.to_ascii_lowercase()) {
        out.push_str(&text[at..start]);
        out.push_str(to);
        at = start + hit.len();
    }
    out + &text[at..]
}

/// `$env:ComSpec[4,26,25]`: tek metinde harfler, listede öğeler.
fn at_index(value: &[String], index: &[String]) -> Value {
    let pick = |i: &String| -> Option<String> {
        let n = i.parse::<i64>().ok()?;
        let of = |len: usize| usize::try_from(if n < 0 { len as i64 + n } else { n }).ok();
        match value {
            [single] if single.contains(UNKNOWN) => None,
            [single] => single.chars().nth(of(single.chars().count())?).map(String::from),
            many => many.get(of(many.len())?).cloned(),
        }
    };
    let picked: Value = index.iter().filter_map(pick).collect();
    if picked.is_empty() { vec![format!("{UNKNOWN}{BUILT}")] } else { picked }
}

fn environment(name: &str) -> Value {
    vec![super::paths::environment(name).unwrap_or_else(|| UNKNOWN.to_string())]
}

fn special_folder(name: &str) -> Value {
    let under = |folder: &str| vec![format!("{}\\{folder}", home())];
    match lower(name).as_str() {
        "userprofile" => vec![home()],
        "windows" | "system" | "systemx86" => environment("windir"),
        "programfiles" | "programfilesx86" => environment("programfiles"),
        "commonapplicationdata" => environment("programdata"),
        "mydocuments" | "personal" => under("Documents"),
        "desktop" | "desktopdirectory" => under("Desktop"),
        "applicationdata" => environment("appdata"),
        "localapplicationdata" => environment("localappdata"),
        _ => unknown(),
    }
}

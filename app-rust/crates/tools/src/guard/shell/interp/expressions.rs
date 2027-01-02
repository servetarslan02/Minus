//! İfadeler, atamalar, türler ve değişkenler.

use super::*;

impl<'a> Shell<'a> {
    pub(in super::super) fn assignment_or_expression(&mut self, text: &mut Text) -> Value {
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

    pub(in super::super) fn expression(&mut self, text: &mut Text) -> Value {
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

    pub(in super::super) fn binary(&mut self, op: &str, left: Value, right: Value) -> Value {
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

    pub(in super::super) fn list(&mut self, text: &mut Text) -> Value {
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

    pub(in super::super) fn unary(&mut self, text: &mut Text) -> Value {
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

    pub(in super::super) fn primary(&mut self, text: &mut Text) -> Value {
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
    pub(in super::super) fn table(&mut self, inner: &str) -> Value {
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
    pub(in super::super) fn typed(&mut self, text: &mut Text) -> Value {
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

    pub(in super::super) fn static_method(&mut self, kind: &str, member: &str, args: Value) -> Value {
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

    pub(in super::super) fn postfix(&mut self, mut value: Value, text: &mut Text) -> Value {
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

    pub(in super::super) fn member(&mut self, value: Value, member: &str, text: &mut Text) -> Value {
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

    pub(in super::super) fn variable(&mut self, text: &mut Text) -> Value {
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

    pub(in super::super) fn lookup(&self, name: &str) -> Value {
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
    pub(in super::super) fn expand(&mut self, raw: &str) -> Value {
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
    pub(in super::super) fn bare_word(&mut self, text: &mut Text, is_name: bool) -> Value {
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
    pub(in super::super) fn argument(&mut self, text: &mut Text) -> Value {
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
}

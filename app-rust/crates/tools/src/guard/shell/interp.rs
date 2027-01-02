//! PowerShell komutunu çalıştırmadan çözümler.

mod statements;
mod expressions;
mod commands;
use super::*;

/// Betiği okuyup her komutu `on_call`'a verir; ilk ret nedeni `refusal`'da kalır.
pub struct Shell<'a> {
    pub(super) on_call: &'a mut dyn FnMut(&Call) -> Result<(), String>,
    pub refusal: Option<String>,
    pub(super) vars: HashMap<String, Value>,
    pub(super) functions: HashMap<String, (Vec<String>, String)>,
    pub(super) aliases: HashMap<String, String>,
    pub(super) cwd: Option<Place>,
    /// Koşullu dal ya da döngü içindeyiz: atama eski değeri silmez, olasılık ekler.
    pub(super) branches: usize,
    pub(super) depth: usize,
    pub(super) steps: usize,
}

pub(super) struct Text {
    pub(super) chars: Vec<char>,
    pub(super) at: usize,
}

impl Text {
    pub(super) fn new(text: &str) -> Self {
        Self { chars: text.chars().collect(), at: 0 }
    }

    pub(super) fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    pub(super) fn ahead(&self, n: usize) -> Option<char> {
        self.chars.get(self.at + n).copied()
    }

    pub(super) fn next(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.at += 1;
        Some(c)
    }

    pub(super) fn eat(&mut self, text: &str) -> bool {
        let found = text.chars().enumerate().all(|(i, c)| self.ahead(i) == Some(c));
        if found {
            self.at += text.chars().count();
        }
        found
    }

    pub(super) fn take_while(&mut self, ok: impl Fn(char) -> bool) -> String {
        let start = self.at;
        while self.peek().is_some_and(&ok) {
            self.at += 1;
        }
        self.chars[start..self.at].iter().collect()
    }

    /// Boşluk, satır devamı ve yorum; `lines` ise satır sonlarını da atlar.
    pub(super) fn skip_space(&mut self, lines: bool) {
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
    pub(super) fn bracketed(&mut self) -> String {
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
    pub(super) fn quoted(&mut self) -> String {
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
    pub(super) fn here_string(&mut self) -> (String, bool) {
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

pub(super) fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Her birleşimi üretir; sayı sınırlıdır.
pub(super) fn concat(left: &[String], right: &[String]) -> Value {
    let empty = [String::new()];
    let (left, right) = (if left.is_empty() { &empty } else { left }, if right.is_empty() { &empty } else { right });
    left.iter().flat_map(|l| right.iter().map(move |r| format!("{l}{r}"))).take(MAX_VALUES).collect()
}

pub(super) fn unknown() -> Value {
    vec![UNKNOWN.to_string()]
}

/// Metin işleminin sonucu; bir parçası bilinmiyorsa öyle işaretlenir.
pub(super) fn built(mut values: Value) -> Value {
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

    pub(super) fn nested<T: Default>(&mut self, work: impl FnOnce(&mut Self) -> T) -> T {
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

}

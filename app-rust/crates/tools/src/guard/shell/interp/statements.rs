//! Deyimler, anahtar sözcükler ve boru hattı.

use super::*;

impl<'a> Shell<'a> {
    pub(in super::super) fn statement(&mut self, text: &mut Text) -> Value {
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
    pub(in super::super) fn keyword(&mut self, word: &str, text: &mut Text) -> bool {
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

    pub(in super::super) fn condition(&mut self, word: &str, inner: &str) {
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

    pub(in super::super) fn pipeline(&mut self, text: &mut Text) -> Value {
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

    pub(in super::super) fn element(&mut self, text: &mut Text, input: Value) -> Value {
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
    pub(in super::super) fn digit_starts_command(&self, text: &Text) -> bool {
        text.chars[text.at..].iter().take_while(|c| !c.is_whitespace() && !matches!(c, '|' | ';' | ')' | '}')).any(|c| c.is_alphabetic())
    }

    /// `& ad`, `. ad`: ad bir ifade ya da düz sözcüktür.
    pub(in super::super) fn invoked(&mut self, text: &mut Text, input: Value) -> Value {
        let name = match text.peek() {
            Some('$' | '(' | '@' | '\'' | '"' | '{') => self.argument(text),
            _ => self.bare_word(text, true),
        };
        self.command(&name, text, input)
    }
}

//! cmd komutlarını çözümler ve ortam değişkenlerini açar.

use super::*;

pub(super) fn cmd_parts(line: &str) -> Vec<String> {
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

pub(super) fn cmd_expand(part: &str, vars: &HashMap<String, String>) -> String {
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

pub(super) fn cmd_words(part: &str) -> Vec<String> {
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

pub(super) fn variables_in(text: &str) -> Vec<String> {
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
pub(super) fn variable_name(text: &mut Text) -> String {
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

pub(super) fn replace_ignoring_case(text: &str, from: &str, to: &str) -> String {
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
pub(super) fn at_index(value: &[String], index: &[String]) -> Value {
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

pub(super) fn environment(name: &str) -> Value {
    vec![super::super::paths::environment(name).unwrap_or_else(|| UNKNOWN.to_string())]
}

pub(super) fn special_folder(name: &str) -> Value {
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

//! Tek yerden kontrol kuralları: aynı iş ikinci kez yazılırsa ya da bir işlev 100 satırı geçerse bu test durur.
use std::{fs, path::Path, path::PathBuf};

const MAX_FN_LINES: usize = 100;

/// (kalıp, yerine kullanılacak ortak araç)
const SINGLE_SOURCE: &[(&str, &str)] = &[
    (".lock().unwrap_or_else(", "minus_core::Locked::locked()"),
    ("0x0800_0000", "minus_core::CREATE_NO_WINDOW"),
    ("0x08000000", "minus_core::CREATE_NO_WINDOW"),
    (".duration_since(UNIX_EPOCH)", "minus_core::since_epoch()"),
    ("format!(\"http://127.0.0.1:{", "minus_core::local_url()"),
    ("format!(\"data: {", "minus_core::sse_data()"),
];

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == "target" || name.contains("test") {
            continue;
        }
        if path.is_dir() {
            sources(&path, out);
        } else if name.ends_with(".rs") {
            out.push(path);
        }
    }
}

/// Dosyanın test modülünden önceki satırları.
fn product_lines(text: &str) -> Vec<&str> {
    let lines: Vec<&str> = text.lines().collect();
    let cut = lines.windows(2).position(|w| w[0].starts_with("#[cfg(test)]") && w[1].starts_with("mod "));
    lines[..cut.unwrap_or(lines.len())].to_vec()
}

fn fn_name(line: &str) -> Option<&str> {
    let mut rest = line.trim_start();
    if let Some(after) = rest.strip_prefix("pub") {
        rest = match after.strip_prefix('(') {
            Some(scoped) => scoped.split_once(')')?.1.trim_start(),
            None => after.trim_start(),
        };
    }
    rest = rest.strip_prefix("async ").unwrap_or(rest);
    rest.strip_prefix("fn ")?.split(|c: char| !c.is_alphanumeric() && c != '_').next()
}

/// Biçimlendirilmiş kodda işlev, başladığı girintideki `}` ile biter.
fn long_functions(lines: &[&str]) -> Vec<(String, usize)> {
    let mut found = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let Some(name) = fn_name(line) else { continue };
        let opens = lines[i..].iter().take(25).find(|l| l.trim_end().ends_with(['{', ';', '}']));
        if !opens.is_some_and(|l| l.trim_end().ends_with('{')) {
            continue;
        }
        let close = format!("{}}}", &line[..line.len() - line.trim_start().len()]);
        let end = lines[i + 1..].iter().position(|l| l.trim_end() == close).map(|j| j + 2);
        if let Some(len) = end.filter(|len| *len > MAX_FN_LINES) {
            found.push((name.to_string(), len));
        }
    }
    found
}

#[test]
fn shared_jobs_are_written_once_and_functions_stay_small() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut files = Vec::new();
    sources(crates, &mut files);
    assert!(files.len() > 100, "kaynak dosyaları bulunamadı");
    let mut problems = Vec::new();
    for file in files {
        let text = fs::read_to_string(&file).unwrap_or_default();
        let lines = product_lines(&text);
        let shown = file.strip_prefix(crates).unwrap().display().to_string().replace('\\', "/");
        for (name, len) in long_functions(&lines) {
            problems.push(format!("{shown}: {name} {len} satır (en çok {MAX_FN_LINES})"));
        }
        // Ortak araçların tanımlandığı yer.
        if shown == "core/src/shared.rs" {
            continue;
        }
        for (i, line) in lines.iter().enumerate().filter(|(_, l)| !l.trim_start().starts_with("//")) {
            for (pattern, instead) in SINGLE_SOURCE {
                if line.contains(pattern) {
                    problems.push(format!("{shown}:{}: `{pattern}` yerine {instead}", i + 1));
                }
            }
        }
    }
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
}

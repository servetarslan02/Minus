//! Denetim notuna giren metin kırpma ve satır farkı.


pub(super) fn tail_of(text: &str, max: usize) -> String {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let text = lines[lines.len().saturating_sub(6)..].join(" | ");
    let skip = text.chars().count().saturating_sub(max);
    if skip == 0 { text } else { format!("…{}", text.chars().skip(skip).collect::<String>()) }
}

/// Uzun metnin başını ve sonunu tutar.
pub(super) fn clip_middle(text: &str, max: usize) -> String {
    let count = text.chars().count();
    if count <= max {
        return text.to_string();
    }
    let (head, tail) = (max * 2 / 3, max / 3);
    format!("{}\n[… {} characters left out …]\n{}", text.chars().take(head).collect::<String>(), count - head - tail, text.chars().skip(count - tail).collect::<String>())
}

/// İki metnin satır farkı, çevresinden ikişer satırla; eklenen ve silinen satır sayısı.
pub(super) fn line_diff(old: &str, new: &str) -> (String, usize, usize) {
    const AROUND: usize = 2;
    let marked = minus_tools::line_diff::marked(old, new);
    let count = |sign: char| marked.iter().filter(|(s, _)| *s == sign).count();
    let (added, removed) = (count('+'), count('-'));
    let changed: Vec<usize> = marked.iter().enumerate().filter(|(_, (s, _))| *s != ' ').map(|(i, _)| i).collect();
    let mut lines: Vec<String> = Vec::new();
    let mut shown_until = 0usize;
    for at in changed {
        let from = at.saturating_sub(AROUND).max(shown_until);
        if from > shown_until || (lines.is_empty() && from > 0) {
            let line = marked[..from].iter().filter(|(s, _)| *s != '-').count() + 1;
            lines.push(format!("@@ line {line} @@"));
        }
        let until = (at + AROUND + 1).min(marked.len());
        lines.extend(marked[from.min(until)..until].iter().map(|(s, l)| format!("{s}{l}")));
        shown_until = until.max(shown_until);
    }
    (lines.join("\n"), added, removed)
}

//! İletide adı geçen becerileri bulur.

use super::*;

/// Satır içi ters tırnaklı kod parçalarını çıkarır.
pub(super) fn without_inline_code(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(start) = rest.find('`') {
        let ticks = rest[start..].chars().take_while(|c| *c == '`').count();
        let after = &rest[start + ticks..];
        out.push_str(&rest[..start]);
        match after.find(&"`".repeat(ticks)) {
            Some(end) => {
                out.push(' ');
                rest = &after[end + ticks..];
            }
            None => {
                out.push_str(&rest[start..start + ticks]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Satırdaki `@ad` sözcükleri. Türkçe ek kesme işaretiyle ayrılır (`@kodlama'yı`); e-posta, adres ve `@paket/ad` sayılmaz.
pub(super) fn mentions_in(line: &str) -> Vec<&str> {
    line.match_indices('@').filter_map(|(at, _)| {
        if line[..at].chars().next_back().is_some_and(|c| c.is_alphanumeric() || matches!(c, '@' | '/' | '.' | '_' | '-' | ':' | '=')) {
            return None;
        }
        let rest = &line[at + 1..];
        let end = rest.find(|c: char| !(c.is_alphanumeric() || c == '-' || c == '_')).unwrap_or(rest.len());
        let mut after = rest[end..].chars();
        let glued = match after.next() {
            Some('@' | '/' | '\\') => true,
            Some('.' | ':') => after.next().is_some_and(|c| c.is_alphanumeric() || c == '/'),
            _ => false,
        };
        (!glued && end > 0).then(|| rest[..end].trim_end_matches(['-', '_']))
    }).collect()
}

/// Mesajda `@ad` ile çağrılan beceriler ve metinleri. Kod blokları sayılmaz. Bütçeyi aşan beceri atlanmaz: başı eklenir,
/// kalanının nereden okunacağı yazılır.
pub fn resolve_skill_mentions(text: &str, skills_dir: &Path) -> Vec<(String, String)> {
    if !text.contains('@') {
        return Vec::new();
    }
    let mut loaded: Vec<(String, String)> = Vec::new();
    let mut room = MENTION_BUDGET_CHARS;
    let mut in_code = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") || line.trim_start().starts_with("~~~") {
            in_code = !in_code;
            continue;
        }
        if in_code || !line.contains('@') {
            continue;
        }
        for name in mentions_in(&without_inline_code(line)) {
            let Some(skill) = find(skills_dir, name) else { continue };
            if skill.content.trim().is_empty() || loaded.iter().any(|(n, _)| *n == skill.name) {
                continue;
            }
            let body = if room < 1000 {
                format!("[NOT LOADED: no room left in this message. Open it with read_skill(name=\"{}\")]", skill.name)
            } else {
                skill_text(&skill, room)
            };
            room = room.saturating_sub(body.chars().count());
            loaded.push((skill.name.clone(), body));
        }
    }
    loaded
}

// ---- Yazma ve geçmiş ----

//! `modeller.ini` okuma ve yazma.

use std::{collections::BTreeMap, fmt::Write};

pub type IniSections = BTreeMap<String, BTreeMap<String, String>>;

pub fn parse_ini_sections(raw: &str) -> IniSections {
    let raw = raw.strip_prefix('\u{FEFF}').unwrap_or(raw);
    let mut sections: IniSections = BTreeMap::new();
    let mut cur = String::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            cur = trimmed[1..trimmed.len() - 1].trim().to_string();
            sections.entry(cur.clone()).or_default();
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            sections
                .entry(cur.clone())
                .or_default()
                .insert(k.trim().to_string(), v.trim().to_string());
        }
    }
    sections
}

fn sanitize_ini_token(s: &str) -> String {
    s.replace(['\r', '\n'], " ")
}

/// Bölümlerin dosyaya yazılacak metni; ortak `[*]` bölümü en üstte durur.
pub fn render_ini_sections(sections: &IniSections) -> String {
    let mut out = String::from("; Minus model ayarlari (Rust Web Kontrol Merkezi).\nversion = 1\n\n");
    let shared = sections.get_key_value("*");
    let models = sections.iter().filter(|(name, _)| !matches!(name.as_str(), "*" | ""));
    for (name, keys) in shared.into_iter().chain(models) {
        let _ = writeln!(out, "[{}]", sanitize_ini_token(name));
        for (key, value) in keys {
            let _ = writeln!(out, "{} = {}", sanitize_ini_token(key), sanitize_ini_token(value));
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn section(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn line_breaks_cannot_inject_a_section() {
        let evil = section(&[("model", "good.gguf\n[injected]\nevil = 1")]);
        let parsed = parse_ini_sections(&render_ini_sections(&IniSections::from([("demo".into(), evil)])));
        assert!(!parsed.contains_key("injected"));
    }

    #[test]
    fn rendered_sections_parse_back() {
        let sections = IniSections::from([
            ("*".into(), section(&[("ctx-size", "160144"), ("temp", "0.8")])),
            ("qwen4-test".into(), section(&[("model", "test.gguf")])),
        ]);
        let mut parsed = parse_ini_sections(&render_ini_sections(&sections));
        parsed.remove(""); // `version = 1` başlığı
        assert_eq!(parsed, sections);
    }

    #[test]
    fn parse_ini_sections_strips_utf8_bom() {
        let with_bom = "\u{FEFF}[*]\nctx-size = 65536\n[qwen4]\ntemp = 0.7\n";
        let parsed = parse_ini_sections(with_bom);
        assert_eq!(
            parsed.get("*").and_then(|s| s.get("ctx-size")).map(String::as_str),
            Some("65536"),
            "UTF-8 BOM ilk [*] bölüm başlığını bozmamalı"
        );
        assert_eq!(
            parsed.get("qwen4").and_then(|s| s.get("temp")).map(String::as_str),
            Some("0.7")
        );

        // Yıkıcı: yalnızca BOM, BOM + yorum, boş dize
        assert!(parse_ini_sections("\u{FEFF}").is_empty());
        assert!(parse_ini_sections("\u{FEFF}; yorum\n# yorum\n").is_empty());
    }
}

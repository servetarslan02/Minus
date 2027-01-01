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

/// `wanted` ayarlarını `raw` metnine işler: yorumlar, sıra ve değişmeyen satırlar olduğu gibi kalır.
pub fn merge_ini_sections(raw: &str, wanted: &IniSections) -> String {
    let body = raw.strip_prefix('\u{FEFF}').unwrap_or(raw);
    let current = parse_ini_sections(body);
    if current.keys().all(String::is_empty) && !body.lines().any(|l| l.trim_start().starts_with([';', '#'])) {
        return render_ini_sections(wanted);
    }
    let eol = if body.contains("\r\n") { "\r\n" } else { "\n" };
    let mut out: Vec<String> = Vec::new();
    let mut left = wanted.clone();
    left.remove("");
    let mut name = String::new();
    let mut keep = true;
    for line in body.lines() {
        let text = line.trim();
        if text.starts_with('[') && text.ends_with(']') {
            add_missing_keys(&mut out, left.get_mut(&name));
            name = text[1..text.len() - 1].trim().to_string();
            keep = wanted.contains_key(&name);
        } else if keep && !name.is_empty() && !text.starts_with([';', '#']) && let Some((key, old)) = text.split_once('=') {
            let (key, old) = (key.trim(), old.trim());
            match left.get_mut(&name).and_then(|keys| keys.remove(key)) {
                Some(value) if sanitize_ini_token(&value).trim() != old => out.push(format!("{key} = {}", sanitize_ini_token(&value))),
                Some(_) => out.push(line.to_string()),
                None => {}
            }
            continue;
        }
        if keep {
            out.push(line.to_string());
        }
    }
    add_missing_keys(&mut out, left.get_mut(&name));
    for (name, keys) in left.iter_mut().filter(|(name, _)| !current.contains_key(*name)) {
        if out.last().is_some_and(|l| !l.trim().is_empty()) {
            out.push(String::new());
        }
        out.push(format!("[{}]", sanitize_ini_token(name)));
        add_missing_keys(&mut out, Some(keys));
    }
    out.join(eol) + eol
}

/// Bölümün dosyada olmayan ayarlarını, bölümü izleyen boş satırların önüne yazar.
fn add_missing_keys(out: &mut Vec<String>, keys: Option<&mut BTreeMap<String, String>>) {
    let at = out.iter().rposition(|l| !l.trim().is_empty()).map_or(0, |i| i + 1);
    for (key, value) in keys.map(std::mem::take).unwrap_or_default().into_iter().rev() {
        out.insert(at, format!("{} = {}", sanitize_ini_token(&key), sanitize_ini_token(&value)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merging_keeps_comments_and_order() {
        let raw = "; benim notum\r\nversion = 1\r\n\r\n[b]\r\n# hızlı olsun\r\nmodel = b.gguf\r\ntemp = 0.8\r\n\r\n[eski]\r\nmodel = e.gguf\r\n\r\n[a]\r\nmodel = a.gguf\r\n";
        let wanted = IniSections::from([
            ("a".into(), section(&[("model", "a.gguf")])),
            ("b".into(), section(&[("model", "b.gguf"), ("temp", "0.5"), ("top-k", "20")])),
            ("yeni".into(), section(&[("model", "y.gguf")])),
        ]);
        let merged = merge_ini_sections(raw, &wanted);
        assert_eq!(merged, "; benim notum\r\nversion = 1\r\n\r\n[b]\r\n# hızlı olsun\r\nmodel = b.gguf\r\ntemp = 0.5\r\ntop-k = 20\r\n\r\n[a]\r\nmodel = a.gguf\r\n\r\n[yeni]\r\nmodel = y.gguf\r\n");
        assert_eq!(merge_ini_sections(&merged, &wanted), merged, "ikinci kayıt hiçbir şeyi değiştirmez");
        assert_eq!(merge_ini_sections("", &wanted), render_ini_sections(&wanted));
        let evil = IniSections::from([("b".into(), section(&[("model", "x\n[kotu]\ny = 1")]))]);
        assert!(!parse_ini_sections(&merge_ini_sections(raw, &evil)).contains_key("kotu"));
    }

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

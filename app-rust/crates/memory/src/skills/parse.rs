//! Beceri adı ve üst bilgi (frontmatter) işlemleri.

use super::*;

/// En büyük beceri dosyası.
pub const MAX_SKILL_BYTES: usize = 512 * 1024;

/// Tek mesajda `@ad` ile eklenen becerilerin toplam boyutu.
pub(super) const MENTION_BUDGET_CHARS: usize = 32_000;

/// Biçim tanımının açıklama sınırı.
pub(super) const MAX_DESCRIPTION_CHARS: usize = 1024;

pub(super) const INVALID_NAME: &str = "Geçersiz beceri adı";

// ---- Ad ve metin yardımcıları ----

/// Küçük harf ve aksansız: `Güvenlik` ile `guvenlik` aynı sözcüktür.
pub(super) fn fold(text: &str) -> String {
    crate::normalize_tr_lower(text)
        .chars()
        .map(|c| match c {
            'ç' => 'c',
            'ğ' => 'g',
            'ö' => 'o',
            'ş' => 's',
            'ü' | 'û' => 'u',
            'â' => 'a',
            'î' => 'i',
            c => c,
        })
        .collect()
}

pub(super) fn words(folded: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 2 && seen.insert(*w))
        .map(str::to_string)
        .collect()
}

pub(super) fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(super) fn clip(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let cut: String = text.chars().take(max.saturating_sub(1)).collect();
    format!("{}…", cut.trim_end())
}

/// Tek parça, güvenli klasör adı: `[a-zA-Z0-9_-]`, en fazla 64 karakter, Windows aygıt adı değil.
pub fn is_valid_skill_name(name: &str) -> bool {
    let t = name.trim();
    let upper = t.to_ascii_uppercase();
    let device = matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (upper.len() == 4 && (upper.starts_with("COM") || upper.starts_with("LPT")) && upper.as_bytes()[3].is_ascii_digit());
    !t.is_empty()
        && t.len() <= 64
        && !t.starts_with('-')
        && !device
        && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Serbest yazılmış addan klasör adı: `İleri Güvenlik!` → `ileri-guvenlik`.
pub fn skill_slug(raw: &str) -> String {
    let mut out = String::new();
    for c in fold(raw.trim()).chars() {
        let c = if c.is_ascii_alphanumeric() || c == '_' { c } else { '-' };
        if out.len() < 64 && !(c == '-' && (out.is_empty() || out.ends_with('-'))) {
            out.push(c);
        }
    }
    out.trim_matches(['-', '_']).to_string()
}

/// `${CLAUDE_SKILL_DIR}` yerine becerinin gerçek klasörü. Sohbetler kendi klasöründe çalıştığı için becerideki
/// betiklere ancak tam yolla ulaşılır; yol dosyada değil, okunurken belirlenir.
pub fn resolve_skill_dir(text: &str, skill_dir: &Path) -> String {
    text.replace("${CLAUDE_SKILL_DIR}", &skill_dir.to_string_lossy().replace('\\', "/"))
}

// ---- Dosya başındaki YAML ----

/// `---` satırları arasındaki YAML ve ardından gelen gövde. Yoksa `None`.
pub(super) fn split_frontmatter(text: &str) -> Option<(&str, &str)> {
    let text = text.trim_start_matches('\u{feff}');
    let first = text.split_inclusive('\n').next()?;
    if first.trim_end() != "---" {
        return None;
    }
    let rest = &text[first.len()..];
    let mut at = 0;
    for line in rest.split_inclusive('\n') {
        if line.trim_end() == "---" {
            return Some((&rest[..at], &rest[at + line.len()..]));
        }
        at += line.len();
    }
    None
}

/// Üst düzey `anahtar` ve altındaki girintili satırlarla birlikte ham metni.
pub(super) fn yaml_blocks(yaml: &str) -> Vec<(&str, String)> {
    let mut blocks: Vec<(&str, String)> = Vec::new();
    for line in yaml.lines() {
        let top = !line.starts_with([' ', '\t', '#', '-']) && !line.trim().is_empty();
        match line.split_once(':') {
            Some((key, _)) if top => blocks.push((key.trim(), line.to_string())),
            _ => {
                if let Some((_, raw)) = blocks.last_mut() {
                    raw.push('\n');
                    raw.push_str(line);
                }
            }
        }
    }
    blocks
}

pub(super) fn parse_yaml(yaml: &str) -> Map<String, Value> {
    if let Ok(map) = serde_saphyr::from_str::<Map<String, Value>>(yaml) {
        return map;
    }
    // Elle yazılmış dosyalarda sık görülen `description: Web: sayfa açma` geçerli YAML değildir; değer satırdan alınır.
    yaml_blocks(yaml)
        .into_iter()
        .filter_map(|(key, raw)| {
            let value = one_line(raw.split_once(':')?.1);
            let plain = ['"', '\''].iter().find_map(|q| value.strip_prefix(*q)?.strip_suffix(*q)).unwrap_or(&value);
            Some((key.to_string(), json!(plain)))
        })
        .collect()
}

/// YAML'daki `description`; tek satıra indirilir. Yoksa boş.
pub fn extract_skill_description(content: &str) -> String {
    let Some((yaml, _)) = split_frontmatter(content) else { return String::new() };
    parse_yaml(yaml).get("description").and_then(Value::as_str).map(one_line).unwrap_or_default()
}

/// `version` değeri satırdan okunur: tırnaksız `1.10` YAML'da 1.1 sayısına dönüşürdü.
pub(super) fn version_of(yaml: &str) -> Option<String> {
    yaml.lines().find_map(|line| {
        let value = line.trim().strip_prefix("version:")?.split(" #").next()?;
        let value = value.trim().trim_matches(['"', '\'']);
        (!value.is_empty()).then(|| value.to_string())
    })
}

/// Son sayıyı bir artırır: `2.3` → `2.4`, `1.0.9` → `1.0.10`. Sayı değilse `1.1`.
pub(super) fn next_version(old: &str) -> String {
    let mut parts: Vec<u64> = match old.split('.').map(str::parse).collect() {
        Ok(parts) => parts,
        Err(_) => return "1.1".to_string(),
    };
    if parts.len() == 1 {
        parts.push(0);
    }
    if let Some(last) = parts.last_mut() {
        *last = last.saturating_add(1);
    }
    parts.iter().map(u64::to_string).collect::<Vec<_>>().join(".")
}

/// Ad, açıklama ve sürüm yenilenir; eski dosyadaki öbür alanlar (lisans, yazar, izinler) olduğu gibi kalır.
pub(super) fn build_frontmatter(name: &str, description: &str, version: &str, old: &str) -> String {
    let mut out = format!("---\nname: {name}\ndescription: {}\n", json!(one_line(description)));
    for (key, raw) in yaml_blocks(old) {
        if !matches!(key, "name" | "description" | "version" | "metadata") {
            out.push_str(raw.trim_end());
            out.push('\n');
        }
    }
    out.push_str("metadata:\n");
    if let Some(Value::Object(metadata)) = parse_yaml(old).get("metadata") {
        for (key, value) in metadata.iter().filter(|(key, _)| *key != "version") {
            out.push_str(&format!("  {key}: {value}\n"));
        }
    }
    format!("{out}  version: {}\n---\n", json!(version))
}

// ---- Liste ----

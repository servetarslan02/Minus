//! Metin kısaltma, Türkçe küçük harf ve sıralama.


pub(crate) fn truncate_chars(s: &str, max_chars: usize) -> (String, bool) {
    let mut chars = s.chars();
    let out: String = chars.by_ref().take(max_chars).collect();
    let truncated = chars.next().is_some();
    (out, truncated)
}

/// Türkçe `İ`/`I`/`ı`/`i` ve İngilizce `I`/`i` harflerini hem arama hem tekilleştirmede
/// tutarlı eşleşecek şekilde küçük harfe indirger.
pub fn normalize_tr_lower(s: &str) -> String {
    s.to_lowercase().replace('\u{0307}', "").replace('ı', "i")
}

/// Türk alfabesine göre sıralama anahtarı: `ç` c'den, `ı` h'den, `ş` s'den hemen sonra gelir.
pub(crate) fn sort_key_tr(s: &str) -> Vec<u32> {
    let after = |c: char| (u32::from(c) << 1) | 1;
    s.replace('I', "ı").to_lowercase().chars().filter(|c| *c != '\u{0307}').map(|c| match c {
        'ç' => after('c'),
        'ğ' => after('g'),
        'ı' => after('h'),
        'ö' => after('o'),
        'ş' => after('s'),
        'ü' => after('u'),
        c => u32::from(c) << 1,
    }).collect()
}

pub(crate) fn merge_keywords_tr(a: &str, b: &str) -> String {
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut out: Vec<String> = Vec::new();
    for raw in a.split(',').chain(b.split(',')) {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let key = normalize_tr_lower(trimmed);
        if seen.insert(key) {
            out.push(trimmed.to_string());
        }
    }
    out.join(", ")
}

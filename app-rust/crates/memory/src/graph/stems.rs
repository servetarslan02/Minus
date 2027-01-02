//! Türkçe ekleri ayırarak sözcük kökü bulur.

use super::*;

/// Sondan eklemeli dilde kelimenin kökünden sonra gelebilecek ekler (aksansız). Zincir, bunların art arda gelmesidir.
pub(super) const SUFFIXES: &[&str] = &[
    "a", "e", "i", "u", "n", "m", "ya", "ye", "yi", "yu", "na", "ne", "ni", "nu", "da", "de", "ta", "te", "dan", "den", "tan", "ten", "in",
    "un", "nin", "nun", "im", "um", "si", "su", "lar", "ler", "li", "lu", "siz", "suz", "lik", "luk", "ci", "cu", "ca", "ce", "la", "le",
    "yla", "yle", "ki", "miz", "muz", "niz", "nuz", "dir", "dur", "tir", "tur", "s", "es", "ing", "ed",
];

/// Fiil ekleri uzun köklerden sonra aranır; üç harfli köklerde ("sev-") rastlantı az olsun diye yalnızca belirgin olanlar.
pub(super) const SHORT_VERB_SUFFIXES: &[&str] = &["er", "iyor", "uyor", "mek", "mak", "mez", "maz", "miyor", "muyor"];

pub(super) const VERB_SUFFIXES: &[&str] = &[
    "ir", "ur", "ar", "er", "yor", "iyor", "uyor", "di", "du", "ti", "tu", "mis", "mus", "mak", "mek", "ma", "me", "maz", "mez", "miyor",
    "muyor", "digi", "dugu", "tigi", "tugu", "ecek", "acak", "an", "en", "yan", "yen",
];

pub(super) fn is_suffix_chain(tail: &str, stem_length: usize) -> bool {
    if tail.is_empty() {
        return true;
    }
    if tail.len() > 14 || !tail.is_ascii() {
        return false;
    }
    let mut reachable = [false; 15];
    reachable[0] = true;
    for start in 0..tail.len() {
        if !reachable[start] {
            continue;
        }
        let verbs: &[&str] = if stem_length >= 4 { VERB_SUFFIXES } else { SHORT_VERB_SUFFIXES };
        for suffix in SUFFIXES.iter().chain(verbs) {
            if tail[start..].starts_with(suffix) {
                reachable[start + suffix.len()] = true;
            }
        }
    }
    reachable[tail.len()]
}

/// Ünsüz yumuşaması ("kitap" → "kitab-") ve ünlü düşmesi ("şehir" → "şehr-") sonrası kök biçimleri.
pub(super) fn stem_variants(stem: &str) -> Vec<String> {
    let mut variants = Vec::new();
    let mut letters: Vec<char> = stem.chars().collect();
    let Some(&last) = letters.last() else { return variants };
    if let Some(soft) = match last {
        'k' => Some('g'),
        'p' => Some('b'),
        't' => Some('d'),
        _ => None,
    } {
        let end = letters.len() - 1;
        letters[end] = soft;
        variants.push(letters.iter().collect());
        letters[end] = last;
    }
    let length = letters.len();
    if length >= 5 && matches!(letters[length - 2], 'i' | 'u') && !is_vowel(last) && !is_vowel(letters[length - 3]) {
        letters.remove(length - 2);
        variants.push(letters.into_iter().collect());
    }
    variants
}

pub(super) fn is_vowel(c: char) -> bool {
    matches!(c, 'a' | 'e' | 'i' | 'o' | 'u')
}

/// `long`, `stem` kelimesinin ekli hâli mi?
pub(super) fn is_inflection(stem: &str, long: &str) -> bool {
    let length = stem.chars().count();
    if length < 3 {
        return false;
    }
    if long.strip_prefix(stem).is_some_and(|tail| is_suffix_chain(tail, length)) {
        return true;
    }
    stem_variants(stem).iter().any(|v| long.strip_prefix(v.as_str()).is_some_and(|tail| tail.starts_with(is_vowel) && is_suffix_chain(tail, length)))
}

/// Kelimenin ek atılmış olası kökleri, kısadan uzuna; kelimenin kendisi dahil.
pub(super) fn possible_stems(word: &str) -> Vec<String> {
    let mut stems = Vec::new();
    if !word.chars().any(|c| c.is_ascii_digit()) {
        for (length, (cut, _)) in word.char_indices().enumerate().skip(3) {
            if !is_suffix_chain(&word[cut..], length) {
                continue;
            }
            let stem = &word[..cut];
            stems.push(stem.to_string());
            let hard = match stem.chars().next_back() {
                Some('g') => Some('k'),
                Some('b') => Some('p'),
                Some('d') => Some('t'),
                _ => None,
            };
            let vowel_follows = word[cut..].starts_with(is_vowel);
            if let Some(hard) = hard.filter(|_| vowel_follows) {
                stems.push(format!("{}{hard}", &stem[..stem.len() - 1]));
            }
            let ends: Vec<char> = stem.chars().rev().take(2).collect();
            if vowel_follows && length >= 4 && ends.iter().all(|c| !is_vowel(*c)) {
                let (head, tail) = stem.split_at(stem.len() - ends[0].len_utf8());
                stems.extend(["i", "u"].map(|v| format!("{head}{v}{tail}")));
            }
        }
    }
    stems.push(word.to_string());
    stems
}

pub(super) struct Token {
    pub(super) word: String,
    pub(super) stems: Vec<String>,
}

impl Token {
    pub(super) fn new(word: String) -> Self {
        Self { stems: possible_stems(&word), word }
    }

    /// Tam aynı 1, ekli hâli 0.9, yarım yazılmış kelime 0.5.
    pub(super) fn matches(&self, other: &str) -> f64 {
        if self.word == other {
            1.0
        } else if !self.word.chars().take(2).eq(other.chars().take(2)) {
            // Ekler sondadır; başı tutmayan kelime hiçbir biçimde eşleşmez.
            0.0
        } else if self.stems.iter().any(|s| s == other || is_inflection(s, other)) {
            0.9
        } else if self.word.chars().count() >= 3 && other.starts_with(&self.word) {
            0.5
        } else {
            0.0
        }
    }

    /// Dizin sorgusu, aday toplamak içindir; kesin karar `matches` ile verilir.
    pub(super) fn index_expression(&self) -> String {
        if self.word.chars().count() < 3 {
            return format!("\"{}\"", self.word);
        }
        let mut starts: Vec<String> = self.stems.iter().flat_map(|stem| stem_variants(stem).into_iter().chain([stem.clone()])).collect();
        // Kısa baş, onunla başlayan uzunları da kapsar; her baş ayrı bir dizin taramasıdır.
        starts.sort();
        starts.dedup_by(|longer, shorter| longer.starts_with(shorter.as_str()));
        starts.iter().map(|s| format!("\"{s}\"*")).collect::<Vec<_>>().join(" OR ")
    }
}

pub(super) static STOP: LazyLock<HashSet<String>> = LazyLock::new(|| {
    const MORE: &[&str] = &["da", "de", "mi", "mu", "ne", "ya", "ki", "un", "in", "is", "on", "to", "of", "at", "by", "or", "an", "as", "it", "be", "do", "no", "if", "nerede", "nereden"];
    STOPWORDS.iter().chain(MORE).flat_map(|w| words(w)).collect()
});

/// Sorgunun ayırt edici kelimeleri. Uzun metinde soru başta ya da sondadır; ikisinden de alınır.
pub(super) fn query_tokens(text: &str) -> Vec<Token> {
    const EACH_END: usize = 16;
    let mut seen = HashSet::new();
    let distinct: Vec<String> = words(text)
        .into_iter()
        .filter(|w| (w.chars().count() >= 2 || w.chars().all(|c| c.is_ascii_digit())) && w.chars().count() <= 64 && !STOP.contains(w) && seen.insert(w.clone()))
        .collect();
    let skipped = distinct.len().saturating_sub(2 * EACH_END);
    distinct.into_iter().enumerate().filter(|(i, _)| *i < EACH_END || *i >= EACH_END + skipped).map(|(_, w)| Token::new(w)).collect()
}

// ---- Sorgu ----

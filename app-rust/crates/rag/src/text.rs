//! Metin hazırlığı: aramada kullanılan sözcükler ve belgenin parçalara bölünmesi.

use std::collections::HashSet;

/// Parçanın hedef ve en küçük uzunluğu (karakter). Hedef, 512 belirteçlik gömme modellerine de sığar.
const TARGET: usize = 1200;
const SMALL: usize = 300;
/// Aynı başlık altında bölünen metinde sonraki parçaya taşınan son cümlelerin sınırı.
const OVERLAP: usize = 160;
/// Türkçede ekler sonda olduğundan sözcüğün ilk beş harfi gövde yerine geçer.
const STEM: usize = 5;

/// Küçük harf, aksansız: `Iğdır`, `IĞDIR` ve `igdir` aynı yazılır.
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().flat_map(char::to_lowercase) {
        match c {
            '\u{300}'..='\u{36f}' => {}
            'ı' | 'î' => out.push('i'),
            'ş' => out.push('s'),
            'ğ' => out.push('g'),
            'ç' => out.push('c'),
            'ö' => out.push('o'),
            'ü' | 'û' => out.push('u'),
            'â' => out.push('a'),
            c => out.push(c),
        }
    }
    out
}

const MONTHS: [&str; 12] = ["ocak", "subat", "mart", "nisan", "mayis", "haziran", "temmuz", "agustos", "eylul", "ekim", "kasim", "aralik"];

/// Aynı sayı ve tarihin öteki yazılışı: `55.000` için `55000`, `05.03.2026` için `5` ve `mart`.
fn other_spellings(text: &str, out: &mut Vec<String>) {
    for raw in text.split(|c: char| !c.is_ascii_digit() && !matches!(c, '.' | '/' | '-')) {
        let token = raw.trim_matches(['.', '/', '-']);
        if token.len() < 5 {
            continue;
        }
        let parts: Vec<&str> = token.split(['.', '/', '-']).collect();
        if !token.contains(['/', '-']) && parts.len() > 1 && (1..=3).contains(&parts[0].len()) && parts[1..].iter().all(|p| p.len() == 3) {
            out.push(parts.concat());
        } else if let [a, b, c] = parts[..] {
            let day = if a.len() == 4 { c } else if c.len() == 4 { a } else { continue };
            if let (Ok(1..=31), Ok(month @ 1..=12)) = (day.parse::<u8>(), b.parse::<usize>()) {
                out.push(MONTHS[month - 1].into());
                if let Some(short) = day.strip_prefix('0') {
                    out.push(short.into());
                }
            }
        }
    }
}

/// Sözcükler; `runScheduledTask` gibi birleşik adların parçaları, sayı ve tarihlerin öteki yazılışları ayrıca eklenir.
pub fn words(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for raw in text.split(|c: char| !c.is_alphanumeric() && !('\u{300}'..='\u{36f}').contains(&c)).filter(|w| !w.is_empty()) {
        out.push(fold(raw));
        let humps: Vec<usize> = raw.char_indices().zip(raw.chars().skip(1)).filter(|((_, a), b)| a.is_lowercase() && b.is_uppercase()).map(|((i, a), _)| i + a.len_utf8()).collect();
        if !humps.is_empty() {
            let edges = || std::iter::once(0).chain(humps.iter().copied());
            out.extend(edges().zip(edges().skip(1).chain([raw.len()])).map(|(from, to)| fold(&raw[from..to])));
        }
    }
    other_spellings(text, &mut out);
    out.retain(|w| !w.is_empty());
    out
}

pub fn stem(word: &str) -> &str {
    if word.bytes().any(|b| b.is_ascii_digit()) {
        return word;
    }
    word.char_indices().nth(STEM).map_or(word, |(end, _)| &word[..end])
}

/// Dilbilgisi sözcükleri: her belgede geçer, neyin arandığını söylemez.
const FUNCTION_WORDS: &str = "acaba ama ancak bana bazi belki ben beni benim bile bir biraz biri birkac biz bize bizi bizim bu buna bunda bundan bunlar \
    bunlari bunu bunun burada cok cunku da daha de degil dahi diger diye dolayi en et etmek ettim evet fakat gibi gore hala hangi hangisi hani \
    hatta hayir hem hemen hep hepsi her herkes hic icin icinde ile ilgili ise iste kadar kac karsi kendi kendisi ki kim kimi kime lutfen mi misin \
    misiniz mu musun musunuz nasil ne neden nedir nerede nereye nereden neyi neye niye niçin o olan olarak oldu oldugu olsun olur on ona onda ondan \
    onlar onlari onu onun orada sana sadece sen seni senin siz size sizi sizin sey simdi soyle suna sunlar sunu sunun tabi tamam tekrar tum \
    uzere var ve veya ya yada yani yine yok zaten \
    a about all also am an and any are as at be been but by can could did do does for from get had has have he her his how i if in into is it its \
    just me my no not of off or our out she should so some than that the their them then there these they this to too us was we were what when \
    where which who why will with would you your";

/// Sorgunun aranacak sözcükleri, yinelenmeden. Yalnızca dilbilgisi sözcüklerinden oluşuyorsa hepsi.
pub fn query_words(query: &str) -> Vec<String> {
    let function: HashSet<String> = FUNCTION_WORDS.split_whitespace().map(fold).collect();
    let mut seen = HashSet::new();
    // `şu` ile `su` aynı yazılır; yalnızca ikincisi aranacak bir şeydir.
    let query: Vec<&str> = query.split_whitespace().filter(|w| w.to_lowercase() != "şu").collect();
    let all: Vec<String> = words(&query.join(" ")).into_iter().filter(|w| seen.insert(w.clone())).take(64).collect();
    let content: Vec<String> = all.iter().filter(|w| !function.contains(*w)).cloned().collect();
    let mut chosen = if content.is_empty() { all } else { content };
    chosen.truncate(24);
    chosen
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    /// Parçanın altında bulunduğu başlıklar: `Kurulum › Windows`.
    pub heading: String,
    pub text: String,
}

/// Belgeyi başlık, paragraf ve kod bloğu sınırlarından böler; hiçbir sözcük ortadan kesilmez.
/// `code`: `#` ile başlayan satır başlık değil, kod satırıdır.
pub fn split(text: &str, code: bool) -> Vec<Piece> {
    let text = text.replace('\u{feff}', "").replace("\r\n", "\n").replace(['\r', '\0'], "\n");
    let mut out: Vec<Piece> = Vec::new();
    let mut headings: Vec<(usize, String)> = Vec::new();
    let mut current = Piece { heading: String::new(), text: String::new() };
    let mut length = 0;
    for block in blocks(&text, code) {
        if let Some((level, title)) = heading_of(&block, code) {
            headings.retain(|(l, _)| *l < level);
            headings.push((level, title));
        }
        let path = || headings.iter().map(|(_, t)| t.as_str()).collect::<Vec<_>>().join(" › ");
        let starts_section = heading_of(&block, code).is_some();
        for part in fit(&block) {
            let size = part.chars().count();
            if length > 0 && (length + size + 2 > TARGET || (starts_section && length >= SMALL)) {
                let carried = if starts_section { String::new() } else { last_sentences(&current.text) };
                out.push(std::mem::replace(&mut current, Piece { heading: path(), text: carried }));
                length = current.text.chars().count();
                // Taşınan parça yeni bölümle birlikte sınırı aşıyorsa bırakılır.
                if length + size + 2 > TARGET {
                    current.text.clear();
                    length = 0;
                }
            }
            if length == 0 {
                current.heading = path();
            } else {
                current.text.push_str("\n\n");
                length += 2;
            }
            current.text.push_str(&part);
            length += size;
        }
    }
    if !current.text.trim().is_empty() {
        out.push(current);
    }
    out
}

fn heading_of(block: &str, code: bool) -> Option<(usize, String)> {
    if code {
        return None;
    }
    let line = block.lines().next()?;
    let level = line.bytes().take_while(|b| *b == b'#').count();
    let title = line.get(level..)?.strip_prefix(' ')?.trim().trim_end_matches('#').trim();
    ((1..=6).contains(&level) && !title.is_empty()).then(|| (level, title.chars().take(120).collect()))
}

/// Boş satırla ayrılan paragraflar; başlık satırı yeni blok açar, ``` ile çevrili kod bölünmez.
fn blocks(text: &str, code: bool) -> Vec<String> {
    let mut out: Vec<String> = vec![String::new()];
    let mut fence: Option<&str> = None;
    for line in text.lines() {
        let start = line.trim_start();
        let marker = ["```", "~~~"].into_iter().find(|m| start.starts_with(m));
        let open = fence.is_some();
        match (fence, marker) {
            (None, Some(_)) => fence = marker,
            (Some(f), Some(m)) if f == m => fence = None,
            _ => {}
        }
        if !open && (line.trim().is_empty() || heading_of(line, code).is_some()) {
            out.push(String::new());
        }
        if let Some(block) = out.last_mut().filter(|b| !b.is_empty() || !line.trim().is_empty()) {
            if !block.is_empty() {
                block.push('\n');
            }
            block.push_str(line.trim_end());
        }
    }
    out.retain(|b| !b.trim().is_empty());
    out
}

/// Hedefe sığmayan bloğu sırasıyla satır, cümle, sözcük ve en sonda karakter sınırından böler.
fn fit(block: &str) -> Vec<String> {
    if block.chars().count() <= TARGET {
        return vec![block.to_string()];
    }
    // Önceki parçadan taşınan cümlelere yer kalır.
    const ROOM: usize = TARGET - OVERLAP - 2;
    fn cut(text: &str, rest: &[fn(char, char) -> bool], out: &mut Vec<String>) {
        let size = text.chars().count();
        let mut push = |piece: &str| match out.last_mut() {
            Some(last) if last.chars().count() + piece.chars().count() <= ROOM => last.push_str(piece),
            _ => out.push(piece.to_string()),
        };
        if size <= ROOM {
            return push(text);
        }
        let Some((is_edge, rest)) = rest.split_first() else {
            for piece in text.chars().collect::<Vec<_>>().chunks(ROOM) {
                push(&piece.iter().collect::<String>());
            }
            return;
        };
        let mut from = 0;
        let edges: Vec<usize> = text.char_indices().zip(text.chars().skip(1)).filter(|((_, a), b)| is_edge(*a, *b)).map(|((i, a), _)| i + a.len_utf8()).collect();
        for to in edges.into_iter().chain([text.len()]) {
            cut(&text[from..to], rest, out);
            from = to;
        }
    }
    let mut out = Vec::new();
    cut(block, &[|a, _| a == '\n', |a, b| matches!(a, '.' | '!' | '?' | '…' | ';') && b.is_whitespace(), |a, _| a.is_whitespace()], &mut out);
    out.iter().map(|p| p.trim_matches('\n').trim_end().to_string()).filter(|p| !p.trim().is_empty()).collect()
}

/// Metnin sonundaki, `OVERLAP`'a sığan tam cümleler ya da satırlar.
fn last_sentences(text: &str) -> String {
    let Some((from, _)) = text.char_indices().rev().nth(OVERLAP) else { return String::new() };
    let tail = &text[from..];
    let edge = tail.char_indices().zip(tail.chars().skip(1)).find(|((_, a), b)| *a == '\n' || (matches!(a, '.' | '!' | '?' | '…') && b.is_whitespace()));
    edge.map_or(String::new(), |((i, a), _)| tail[i + a.len_utf8()..].trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_ignore_turkish_case_accents_and_split_code_names() {
        assert_eq!(words("IĞDIR Iğdır ığdır"), ["igdir"; 3]);
        assert_eq!(words("İstanbul'un"), ["istanbul", "un"]);
        assert_eq!(words("runScheduledTask(kv_cache)"), ["runscheduledtask", "run", "scheduled", "task", "kv", "cache"]);
        assert_eq!((stem("kazanlarimiz"), stem("su"), stem("q4k5m6x7")), ("kazan", "su", "q4k5m6x7"));
    }

    #[test]
    fn numbers_and_dates_match_however_they_are_written() {
        let has = |text: &str, wanted: &[&str]| wanted.iter().all(|w| words(text).contains(&w.to_string()));
        assert!(has("55.000 TL", &["55", "000", "55000"]) && has("1.250.000,50", &["1250000"]));
        assert!(has("15.03.2026", &["15", "mart", "2026"]) && has("2026-08-05", &["5", "agustos"]) && has("01/12/2026'da", &["1", "aralik"]));
        for text in ["192.168.1.1", "v1.2.3", "45.13.2026", "3.14", "0212-000-00-00"] {
            assert!(words(text).iter().all(|w| text.contains(w.as_str())), "{text}: {:?}", words(text));
        }
    }

    #[test]
    fn short_and_everyday_words_can_be_searched() {
        assert_eq!(query_words("Su puanı kimin?"), ["su", "puani", "kimin"], "`su`, `puan`, `kim` eskiden atılıyordu");
        assert_eq!(query_words("bu belgede kazan hakkında ne var"), ["belgede", "kazan", "hakkinda"]);
        assert_eq!(query_words("şu kazan"), ["kazan"]);
        assert_eq!(query_words("bu ne"), ["bu", "ne"]);
    }

    #[test]
    fn splits_at_headings_and_carries_their_path() {
        let body = "Cümle burada sürüyor. ".repeat(30);
        let pieces = split(&format!("# Kılavuz\n\n{body}\n\n## Windows\n\n{body}\n\n## Linux\r\n\r\n{body}"), false);
        let paths: Vec<&str> = pieces.iter().map(|p| p.heading.as_str()).collect();
        assert_eq!(paths, ["Kılavuz", "Kılavuz › Windows", "Kılavuz › Linux"]);
        assert!(pieces[2].text.starts_with("## Linux") && !pieces[2].text.contains('\r'));
        assert!(split("# yorum\nx = 1", true)[0].heading.is_empty(), "koddaki `#` başlık değildir");
    }

    #[test]
    fn never_cuts_inside_a_word_and_keeps_every_word() {
        let long: String = (0..3000).map(|i| format!("sözcük{i}{}", if i % 13 == 0 { ". " } else { " " })).collect();
        let pieces = split(&long, false);
        assert!(pieces.len() > 10 && pieces.iter().all(|p| p.text.chars().count() <= TARGET), "{}", pieces.len());
        let found: HashSet<&str> = pieces.iter().flat_map(|p| p.text.split([' ', '.', '\n'])).filter(|w| !w.is_empty()).collect();
        assert_eq!(found.len(), 3000, "kesilen ya da kaybolan sözcük var");
        assert!(pieces[1].text.len() > 100 && pieces[0].text.contains(pieces[1].text.split('.').next().unwrap()), "parçalar cümleyle örtüşür");
        assert!(split(&"a".repeat(5000), false).iter().all(|p| p.text.len() <= TARGET));
    }

    #[test]
    fn code_fences_stay_whole_and_empty_text_gives_nothing() {
        let text = "Giriş.\n\n```rust\nfn main() {\n\n    println!(\"# merhaba\");\n}\n```\n\nSonuç.";
        let pieces = split(text, false);
        assert_eq!(pieces.len(), 1);
        assert!(pieces[0].text.contains("fn main() {\n\n    println!"));
        assert!(split(" \n\r\n\u{feff} ", false).is_empty());
    }
}

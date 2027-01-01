//! Notların bellekteki ters dizini. Her aramada klasör listelenir, yalnızca değişen dosyalar yeniden okunur.

use super::{note_files, read_text};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock, PoisonError},
    time::SystemTime,
};

/// Başlık satırındaki ve dosya adındaki sözcüklerin ağırlığı.
const HEADING_WEIGHT: f32 = 2.5;
const NAME_WEIGHT: f32 = 5.0;
const SNIPPET_CHARS: usize = 220;
/// BM25 sabitleri.
const K1: f32 = 1.2;
const B: f32 = 0.6;
const MAX_DIRS: usize = 4;

pub struct Hit {
    pub name: String,
    pub score: f64,
    /// Eşleşmenin 1'den başlayan satırı; yalnızca adı eşleşen notta 1.
    pub line: usize,
    pub snippet: String,
}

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

fn words(folded: &str) -> impl Iterator<Item = &str> {
    folded.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty())
}

/// Harf ekleme, silme, değiştirme ve komşu harf yer değişimi sayısı; `max`'ı aşarsa `None`.
pub fn edit_distance(a: &str, b: &str, max: usize) -> Option<usize> {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.len().abs_diff(b.len()) > max {
        return None;
    }
    let mut before: Vec<usize> = Vec::new();
    let mut last: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut row = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            let same = usize::from(a[i - 1] != b[j - 1]);
            row[j] = (last[j] + 1).min(row[j - 1] + 1).min(last[j - 1] + same);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                row[j] = row[j].min(before[j - 2] + 1);
            }
        }
        if row.iter().min().is_some_and(|m| *m > max) {
            return None;
        }
        before = std::mem::replace(&mut last, row);
    }
    last.last().copied().filter(|d| *d <= max)
}

/// Sorgudaki sözcüğün nottaki sözcükle ne kadar eşleştiği: 1 tam, 0 hiç.
fn closeness(wanted: &str, word: &str) -> f32 {
    if wanted == word {
        return 1.0;
    }
    let (w, t) = (wanted.chars().count(), word.chars().count());
    if word.starts_with(wanted) {
        // `sunucu` → `sunucunun`
        return if w >= 3 { 0.85 } else { 0.4 };
    }
    let shared = wanted.chars().zip(word.chars()).take_while(|(a, b)| a == b).count();
    // Ortak gövde: `çorbalar` ile `çorbası`, `sunucuları` ile `sunucu`.
    if shared >= 4 && shared * 10 >= w.max(t) * 6 {
        return 0.6;
    }
    if w >= 4 && word.contains(wanted) { 0.4 } else { 0.0 }
}

struct Doc {
    stamp: (Option<SystemTime>, u64),
    words: f32,
    live: bool,
}

#[derive(Default)]
struct Index {
    docs: Vec<(String, PathBuf, Doc)>,
    by_name: HashMap<String, usize>,
    terms: HashMap<Box<str>, Vec<(u32, f32)>>,
}

type Terms = HashMap<Box<str>, f32>;

fn analyze(name: &str, text: &str) -> (Terms, f32) {
    let mut terms = Terms::new();
    let mut count = 0.0;
    let mut add = |line: &str, weight: f32| {
        for word in words(line) {
            count += 1.0;
            match terms.get_mut(word) {
                Some(w) => *w += weight,
                None => drop(terms.insert(word.into(), weight)),
            }
        }
    };
    for line in fold(text.trim_start_matches('\u{feff}')).lines() {
        add(line, if line.starts_with('#') { HEADING_WEIGHT } else { 1.0 });
    }
    let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
    add(&fold(stem), NAME_WEIGHT);
    (terms, count)
}

impl Index {
    fn refresh(&mut self, dir: &Path) {
        let mut seen = vec![false; self.docs.len()];
        let mut changed = Vec::new();
        for (name, path, meta) in note_files(dir) {
            let stamp = (meta.modified().ok(), meta.len());
            match self.by_name.get(&name) {
                Some(&at) if self.docs[at].2.stamp == stamp => seen[at] = true,
                _ => changed.push((name, path, stamp)),
            }
        }
        for (at, seen) in seen.into_iter().enumerate() {
            if !seen && self.docs[at].2.live {
                self.docs[at].2.live = false;
                self.by_name.remove(&self.docs[at].0);
            }
        }
        let threads = std::thread::available_parallelism().map_or(4, usize::from).min(8);
        let read: Vec<_> = std::thread::scope(|s| {
            let parts: Vec<_> = changed.chunks(changed.len().div_ceil(threads).max(1)).map(|part| {
                s.spawn(move || part.iter().map(|(name, path, _)| analyze(name, &read_text(path).unwrap_or_default())).collect::<Vec<_>>())
            }).collect();
            parts.into_iter().flat_map(|p| p.join().unwrap_or_default()).collect()
        });
        for ((name, path, stamp), (terms, words)) in changed.into_iter().zip(read) {
            let id = self.docs.len() as u32;
            self.by_name.insert(name.clone(), id as usize);
            self.docs.push((name, path, Doc { stamp, words, live: true }));
            for (term, weight) in terms {
                self.terms.entry(term).or_default().push((id, weight));
            }
        }
        if self.docs.len() > 64 && self.docs.len() > 2 * self.by_name.len() {
            self.compact();
        }
    }

    /// Değişen ve silinen notların eski girişlerini atar.
    fn compact(&mut self) {
        let mut moved = vec![None; self.docs.len()];
        let mut kept = Vec::with_capacity(self.by_name.len());
        for (at, doc) in std::mem::take(&mut self.docs).into_iter().enumerate() {
            if doc.2.live {
                moved[at] = Some(kept.len() as u32);
                self.by_name.insert(doc.0.clone(), kept.len());
                kept.push(doc);
            }
        }
        self.docs = kept;
        self.terms.retain(|_, list| {
            *list = list.iter().filter_map(|(id, w)| Some((moved[*id as usize]?, *w))).collect();
            !list.is_empty()
        });
    }

    fn rank(&self, wanted: &[String]) -> Vec<(u32, f32, usize)> {
        let total = self.by_name.len().max(1) as f32;
        let average = self.docs.iter().filter(|d| d.2.live).map(|d| d.2.words).sum::<f32>() / total;
        let mut scores: HashMap<u32, (f32, usize)> = HashMap::new();
        for word in wanted {
            let gather = |how: &dyn Fn(&str) -> f32| {
                let mut found: HashMap<u32, f32> = HashMap::new();
                for (term, list) in &self.terms {
                    let near = how(term);
                    if near > 0.0 {
                        for (id, weight) in list.iter().filter(|(id, _)| self.docs[*id as usize].2.live) {
                            *found.entry(*id).or_default() += near * weight;
                        }
                    }
                }
                found
            };
            let length = word.chars().count();
            let listed = self.terms.get(word.as_str()).into_iter().flatten().filter(|(id, _)| self.docs[*id as usize].2.live);
            let exact: HashMap<u32, f32> = listed.copied().collect();
            let mut near = gather(&|term| if term == word { 0.0 } else { closeness(word, term) });
            if exact.is_empty() && near.is_empty() && length >= 5 {
                // Hiç eşleşme yoksa yazım hatası aranır.
                let allowed = if length >= 8 { 2 } else { 1 };
                near = gather(&|term| if edit_distance(word, term, allowed).is_some() { 0.5 } else { 0.0 });
            }
            // Birebir yazım ile ekli yazım ayrı tartılır: seyrek geçen tam sözcük, sık geçen kökün içinde erimez.
            let mut matched: HashMap<u32, f32> = HashMap::new();
            for (found, share) in [(exact, 1.0), (near, 0.5)] {
                let rarity = (1.0 + (total - found.len() as f32 + 0.5) / (found.len() as f32 + 0.5)).ln();
                for (id, weight) in found {
                    let size = K1 * (1.0 - B + B * self.docs[id as usize].2.words / average.max(1.0));
                    *matched.entry(id).or_default() += share * rarity * weight * (K1 + 1.0) / (weight + size);
                }
            }
            for (id, score) in matched {
                let entry = scores.entry(id).or_default();
                entry.0 += score;
                entry.1 += 1;
            }
        }
        // Sorgunun yarısını karşılayan not, hepsini karşılayanın önüne geçmesin.
        let mut ranked: Vec<_> = scores.into_iter().map(|(id, (score, hits))| (id, score * hits as f32 / wanted.len() as f32, hits)).collect();
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| self.docs[a.0 as usize].0.cmp(&self.docs[b.0 as usize].0)));
        ranked
    }
}

/// En çok sorgu sözcüğü taşıyan satır; sözcükler yan yanaysa o satır yeğlenir.
fn best_line(text: &str, wanted: &[String]) -> (usize, String, bool) {
    let text = text.trim_start_matches('\u{feff}');
    let phrase = wanted.join(" ");
    let pick = |how: &dyn Fn(&str, &str) -> f32| {
        let mut best = (0.0, 1, "", false);
        for (i, line) in text.lines().enumerate() {
            let folded = fold(line);
            let parts: Vec<&str> = words(&folded).collect();
            let mut score: f32 = wanted.iter().map(|w| parts.iter().map(|t| how(w, t)).fold(0.0, f32::max)).sum();
            let exact = wanted.len() > 1 && parts.join(" ").contains(&phrase);
            if exact {
                score += 1.0;
            }
            if score > best.0 {
                best = (score, i + 1, line, exact);
            }
        }
        best
    };
    let mut best = pick(&closeness);
    if best.2.is_empty() {
        best = pick(&|w, t| if w.len() >= 5 && edit_distance(w, t, 2).is_some() { 1.0 } else { 0.0 });
    }
    let line = if best.2.is_empty() { text.trim_start().lines().next().unwrap_or("") } else { best.2 };
    (best.1, around_match(line.trim(), wanted), best.3)
}

/// Uzun satırda eşleşmenin çevresi.
fn around_match(line: &str, wanted: &[String]) -> String {
    let chars: Vec<char> = line.chars().collect();
    if chars.len() <= SNIPPET_CHARS {
        return line.to_string();
    }
    let mut at = 0;
    let mut start = 0;
    while start < chars.len() {
        let end = (start..chars.len()).find(|i| !chars[*i].is_alphanumeric()).unwrap_or(chars.len());
        let word = fold(&chars[start..end].iter().collect::<String>());
        if end > start && wanted.iter().any(|w| closeness(w, &word) > 0.0) {
            at = start;
            break;
        }
        start = end + 1;
    }
    let from = at.saturating_sub(SNIPPET_CHARS / 3).min(chars.len() - SNIPPET_CHARS);
    let body: String = chars[from..from + SNIPPET_CHARS].iter().collect();
    format!("{}{}{}", if from > 0 { "…" } else { "" }, body.trim(), if from + SNIPPET_CHARS < chars.len() { "…" } else { "" })
}

pub fn search(dir: &Path, query: &str, limit: usize) -> Vec<Hit> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, Index>>> = OnceLock::new();
    let folded = fold(query);
    let mut wanted: Vec<String> = Vec::new();
    for word in words(&folded).filter(|w| w.chars().count() >= 2).take(32) {
        if !wanted.iter().any(|w| w == word) {
            wanted.push(word.to_string());
        }
    }
    if wanted.is_empty() {
        return Vec::new();
    }
    // Cümledeki iki harfli bağlaçlar her notta geçer; asıl sözcükler varken aranmaz.
    if wanted.iter().any(|w| w.chars().count() > 2) {
        wanted.retain(|w| !matches!(w.as_str(), "ve" | "de" | "da" | "ki" | "mi" | "mu" | "bu" | "su" | "ne" | "ya" | "in" | "of" | "to" | "is"));
    }
    let candidates: Vec<(String, PathBuf, f32)> = {
        let mut cache = CACHE.get_or_init(Default::default).lock().unwrap_or_else(PoisonError::into_inner);
        if cache.len() >= MAX_DIRS && !cache.contains_key(dir) {
            cache.clear();
        }
        let index = cache.entry(dir.to_path_buf()).or_default();
        index.refresh(dir);
        index.rank(&wanted).into_iter().take(limit.max(20)).map(|(id, score, _)| {
            let (name, path, _) = &index.docs[id as usize];
            (name.clone(), path.clone(), score)
        }).collect()
    };
    let mut hits: Vec<Hit> = candidates.into_iter().map(|(name, path, score)| {
        let (line, snippet, phrase) = best_line(&read_text(&path).unwrap_or_default(), &wanted);
        Hit { name, score: f64::from(if phrase { score * 1.3 } else { score }), line, snippet }
    }).collect();
    hits.sort_by(|a, b| b.score.total_cmp(&a.score));
    hits.truncate(limit);
    hits
}

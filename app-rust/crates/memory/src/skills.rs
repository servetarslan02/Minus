//! Beceriler: `beceriler/<ad>/SKILL.md` klasörleri (Agent Skills biçimi, agentskills.io).
//!
//! Tek gerçek kaynak dosyadır; kullanıcı klasörü elle de düzenler. Klasör her çağrıda taranır, yalnızca tarihi ya da
//! boyutu değişen dosya yeniden okunur. Katalog, arama, öneri, `@ad` çağrısı ve arayüz aynı listeyi kullanır.
//! Üzerine yazılan `SKILL.md` ve silinen beceri klasörü `veri/beceri-gecmisi/<ad>/` altında kalır.

use crate::{table_exists, with_db_write};
use minus_core::safe_resolve_under;
use rusqlite::params;
use serde_json::{json, Map, Value};
use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// En büyük beceri dosyası.
pub const MAX_SKILL_BYTES: usize = 512 * 1024;
/// Tek mesajda `@ad` ile eklenen becerilerin toplam boyutu.
const MENTION_BUDGET_CHARS: usize = 32_000;
/// Biçim tanımının açıklama sınırı.
const MAX_DESCRIPTION_CHARS: usize = 1024;
const MAX_VERSIONS: usize = 30;
const DELETED_KEPT: Duration = Duration::from_secs(90 * 24 * 3600);

const INVALID_NAME: &str = "Geçersiz beceri adı";

// ---- Ad ve metin yardımcıları ----

/// Küçük harf ve aksansız: `Güvenlik` ile `guvenlik` aynı sözcüktür.
fn fold(text: &str) -> String {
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

fn words(folded: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 2 && seen.insert(*w))
        .map(str::to_string)
        .collect()
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn clip(text: &str, max: usize) -> String {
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
fn split_frontmatter(text: &str) -> Option<(&str, &str)> {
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
fn yaml_blocks(yaml: &str) -> Vec<(&str, String)> {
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

fn parse_yaml(yaml: &str) -> Map<String, Value> {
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
fn version_of(yaml: &str) -> Option<String> {
    yaml.lines().find_map(|line| {
        let value = line.trim().strip_prefix("version:")?.split(" #").next()?;
        let value = value.trim().trim_matches(['"', '\'']);
        (!value.is_empty()).then(|| value.to_string())
    })
}

/// Son sayıyı bir artırır: `2.3` → `2.4`, `1.0.9` → `1.0.10`. Sayı değilse `1.1`.
fn next_version(old: &str) -> String {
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
fn build_frontmatter(name: &str, description: &str, version: &str, old: &str) -> String {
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

struct Skill {
    name: String,
    dir: PathBuf,
    md: PathBuf,
    stamp: (Option<SystemTime>, u64),
    content: String,
    description: String,
    /// Katalogda görünen tek satır: açıklama, yoksa gövdenin ilk satırı.
    summary: String,
    /// `disable-model-invocation: true`: yalnızca kullanıcı `@ad` ile çağırır.
    manual_only: bool,
    name_words: Vec<String>,
    summary_words: Vec<String>,
    /// Aksansız tam metin ve sözcükleri; ilk aramada hazırlanır.
    body: OnceLock<(String, Vec<String>)>,
}

impl Skill {
    fn new(name: String, dir: PathBuf, md: PathBuf, stamp: (Option<SystemTime>, u64), content: String) -> Self {
        let (yaml, body) = split_frontmatter(&content).unwrap_or(("", content.trim_start_matches('\u{feff}')));
        let meta = parse_yaml(yaml);
        let description = meta.get("description").and_then(Value::as_str).map(one_line).unwrap_or_default();
        let first_line = || body.lines().map(|l| one_line(l.trim_start_matches('#'))).find(|l| !l.is_empty() && l != "---");
        let summary = if description.is_empty() { first_line().unwrap_or_else(|| "Kullanılabilir beceri".into()) } else { description.clone() };
        let manual_only = meta.get("disable-model-invocation") == Some(&json!(true));
        Self {
            name_words: words(&fold(&name)),
            summary_words: words(&fold(&summary)),
            body: OnceLock::new(),
            name, dir, md, stamp, description, summary, manual_only, content,
        }
    }

    fn body(&self) -> &(String, Vec<String>) {
        self.body.get_or_init(|| {
            let folded = fold(&self.content);
            let list = words(&folded);
            (folded, list)
        })
    }
}

#[derive(Default)]
struct Shelf {
    skills: Vec<Arc<Skill>>,
    /// Klasörü olup kullanılamayan beceriler ve nedeni.
    skipped: Vec<(String, String)>,
}

fn shelves() -> MutexGuard<'static, HashMap<PathBuf, Arc<Shelf>>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, Arc<Shelf>>>> = OnceLock::new();
    CACHE.get_or_init(Mutex::default).lock().unwrap_or_else(PoisonError::into_inner)
}

/// Becerinin `SKILL.md` dosyasına bakar; değişmediyse eldeki kaydı döner (`true`).
fn open_skill(old: &Shelf, name: &str, dir: PathBuf) -> Result<(Arc<Skill>, bool), String> {
    let md = dir.join("SKILL.md");
    let meta = fs::symlink_metadata(&md).map_err(|_| "SKILL.md yok")?;
    if meta.file_type().is_symlink() {
        return Err("SKILL.md bir bağlantı".into());
    }
    if !meta.is_file() {
        return Err("SKILL.md bir dosya değil".into());
    }
    if meta.len() > MAX_SKILL_BYTES as u64 {
        return Err(format!("SKILL.md {} KB sınırını aşıyor", MAX_SKILL_BYTES / 1024));
    }
    let stamp = (meta.modified().ok(), meta.len());
    if let Some(same) = old.skills.iter().find(|s| s.name == name && s.stamp == stamp) {
        return Ok((same.clone(), true));
    }
    let content = fs::read_to_string(&md).map_err(|e| format!("SKILL.md okunamadı: {e}"))?;
    Ok((Arc::new(Skill::new(name.to_string(), dir, md, stamp, content)), false))
}

/// Klasörü tarar. Ad tek parçadır ve ne klasör ne `SKILL.md` bağlantı (symlink, junction) olabilir; yol bu yüzden
/// kökün dışına çıkamaz.
fn load(skills_dir: &Path) -> Arc<Shelf> {
    let old = shelves().get(skills_dir).cloned().unwrap_or_default();
    let mut shelf = Shelf::default();
    let mut reused = 0;
    for entry in fs::read_dir(skills_dir).into_iter().flatten().flatten() {
        let Ok(name) = entry.file_name().into_string() else { continue };
        let Ok(kind) = entry.file_type() else { continue };
        if name.starts_with(['.', '_']) || !(kind.is_dir() || kind.is_symlink()) {
            continue;
        }
        let mut skip = |why: String| shelf.skipped.push((name.clone(), why));
        if kind.is_symlink() {
            skip("klasör bir bağlantı".into());
            continue;
        }
        if !is_valid_skill_name(&name) {
            skip("klasör adı yalnızca a-z, 0-9, '-' ve '_' içerebilir".into());
            continue;
        }
        match open_skill(&old, &name, entry.path()) {
            Ok((skill, unchanged)) => {
                reused += usize::from(unchanged);
                shelf.skills.push(skill);
            }
            Err(why) => skip(why),
        }
    }
    shelf.skipped.sort();
    if reused == old.skills.len() && reused == shelf.skills.len() && shelf.skipped == old.skipped {
        return old;
    }
    shelf.skills.sort_by_cached_key(|s| (s.name.to_ascii_lowercase(), s.name.clone()));
    let shelf = Arc::new(shelf);
    let mut cache = shelves();
    if cache.len() >= 16 && !cache.contains_key(skills_dir) {
        cache.clear();
    }
    cache.insert(skills_dir.to_path_buf(), shelf.clone());
    shelf
}

/// Beceriyi adıyla bulur; büyük/küçük harf ve Türkçe harf farkına bakmaz. Ad tam tutuyorsa klasörün kalanı taranmaz.
fn find(skills_dir: &Path, name: &str) -> Option<Arc<Skill>> {
    let wanted = fold(name.trim().trim_start_matches('@'));
    if !is_valid_skill_name(&wanted) {
        return None;
    }
    let known = shelves().get(skills_dir).cloned().unwrap_or_default();
    if let Some(name) = known.skills.iter().map(|s| &s.name).find(|n| fold(n) == wanted) {
        let dir = skills_dir.join(name);
        if fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir()) && let Ok((skill, _)) = open_skill(&known, name, dir) {
            return Some(skill);
        }
    }
    load(skills_dir).skills.iter().find(|s| fold(&s.name) == wanted).cloned()
}

pub fn list_skills(skills_dir: &Path) -> Vec<Value> {
    let item = |s: &Arc<Skill>| json!({ "name": s.name, "description": s.description, "path": s.md.to_string_lossy(), "editable": true, "content": s.content });
    load(skills_dir).skills.iter().map(item).collect()
}

/// Klasörde duran ama kullanılamayan beceriler: `(ad, neden)`.
pub fn skipped_skills(skills_dir: &Path) -> Vec<(String, String)> {
    load(skills_dir).skipped.clone()
}

/// Modelin kendi kararıyla açabileceği beceriler: `(ad, tek satır özet)`, ada göre sıralı.
pub fn list_skill_catalog_entries(skills_dir: &Path) -> Vec<(String, String)> {
    load(skills_dir).skills.iter().filter(|s| !s.manual_only).map(|s| (s.name.clone(), s.summary.clone())).collect()
}

/// Sistem istemindeki beceri kataloğu. Açıklamalar sığıyorsa tam yazılır; sığmıyorsa hepsi aynı uzunluğa kısalır,
/// yine sığmazsa sondakiler `search_skills` aracına bırakılır.
pub fn build_skill_catalog(skills_dir: &Path, max_chars: usize) -> String {
    const SHORTEST: usize = 40;
    let skills = list_skill_catalog_entries(skills_dir);
    if skills.is_empty() {
        return String::new();
    }
    let header = "[MINUS BECERİ KATALOĞU — İhtiyaç halinde read_skill ile oku]";
    let room = max_chars.saturating_sub(header.chars().count());
    let lengths: Vec<(usize, usize)> = skills.iter().map(|(n, d)| (n.chars().count() + 5, d.chars().count())).collect();
    let total = |cap: usize| lengths.iter().map(|(n, d)| n + d.min(&cap)).sum::<usize>();
    let cap = (SHORTEST..=MAX_DESCRIPTION_CHARS).collect::<Vec<_>>().partition_point(|cap| total(*cap) <= room) + SHORTEST - 1;
    let cap = cap.max(SHORTEST);

    let mut out = header.to_string();
    let mut used = 0;
    for (i, (name, summary)) in skills.iter().enumerate() {
        let line = format!("\n- {name}: {}", clip(summary, cap));
        let left = skills.len() - i;
        let footer = format!("\n- ... (+{left} beceri daha; search_skills ile ara)");
        let reserve = if total(cap) > room && left > 1 { footer.chars().count() } else { 0 };
        let len = line.chars().count();
        if used + len + reserve > room {
            if used + footer.chars().count() <= room {
                out.push_str(&footer);
            }
            break;
        }
        out.push_str(&line);
        used += len;
    }
    out
}

// ---- Arama ve öneri ----

/// İki sözcüğün benzerliği (0–1). Türkçe ekler için ortak baş yeter: `derlenmiyor` ~ `derleme`, `rengi` ~ `renk`.
fn likeness(query: &str, word: &str) -> f64 {
    if query == word {
        return 1.0;
    }
    let (a, b) = (query.as_bytes(), word.as_bytes());
    let shorter = a.len().min(b.len());
    if shorter < 4 {
        return 0.0;
    }
    let common = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let soft = |c: u8| match c {
        b'p' => b'b',
        b't' => b'd',
        b'k' => b'g',
        c => c,
    };
    if common == shorter || (common + 1 == shorter && soft(a[common]) == soft(b[common])) {
        return 0.6 + 0.3 * shorter as f64 / a.len().max(b.len()) as f64;
    }
    if common >= 5 && common * 10 >= shorter * 6 { 0.5 } else { 0.0 }
}

fn best(query: &str, list: &[String]) -> f64 {
    list.iter().map(|w| likeness(query, w)).fold(0.0, f64::max)
}

/// Az beceride geçen sözcük daha ayırt edicidir.
fn rarity(total: usize, matching: usize) -> f64 {
    (1.0 + total as f64 / (matching as f64 + 0.5)).ln()
}

/// Ad, açıklama ve metinde sıralı arama; `(sonuçlar, toplam eşleşme)`. Boş sorgu hepsini ada göre verir.
pub fn search_skills(skills_dir: &Path, query: &str, limit: usize) -> (Vec<Value>, usize) {
    let shelf = load(skills_dir);
    let phrase = one_line(&fold(query));
    let query_words = words(&phrase);
    let mut found: Vec<(f64, &Arc<Skill>)> = if phrase.is_empty() {
        shelf.skills.iter().map(|s| (0.0, s)).collect()
    } else {
        let mut scores = vec![0.0; shelf.skills.len()];
        for word in &query_words {
            let hits: Vec<f64> = shelf.skills.iter().map(|s| {
                3.0 * best(word, &s.name_words) + 2.0 * best(word, &s.summary_words) + best(word, &s.body().1)
            }).collect();
            let weight = rarity(hits.len(), hits.iter().filter(|h| **h > 0.0).count());
            scores.iter_mut().zip(&hits).for_each(|(score, hit)| *score += weight * hit);
        }
        for (score, skill) in scores.iter_mut().zip(&shelf.skills) {
            // Sorgunun aynen geçtiği beceri, sözcük ortasında bile olsa (`hub` → `github`) listede kalır.
            if fold(&skill.name).contains(&phrase) {
                *score += 6.0;
            } else if skill.body().0.contains(&phrase) {
                *score += 2.0;
            }
        }
        let floor = scores.iter().copied().fold(0.0, f64::max) * 0.2;
        scores.into_iter().zip(&shelf.skills).filter(|(score, _)| *score > 0.0 && *score >= floor).collect()
    };
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    let total = found.len();
    let rows = found.into_iter().take(limit).map(|(_, s)| json!({
        "name": s.name, "description": s.description, "bytes": s.content.len(), "snippet": clip(&s.summary, 200)
    })).collect();
    (rows, total)
}

/// Mesaja uyan beceri. En az iki ayrı sözcük tutmalı; kararsızsa öneri yapılmaz.
pub fn suggest_skill(skills_dir: &Path, text: &str) -> Option<String> {
    const STOP: &[&str] = &[
        "bir", "bu", "icin", "ile", "olan", "olarak", "var", "nasil", "nedir", "neden", "daha", "cok", "gibi", "ama", "ver", "yap",
        "yeni", "bana", "sonra", "once", "hangi", "kadar", "biraz", "bakar", "misin", "musun", "the", "and", "for", "with", "that", "this", "use", "skill",
    ];
    const ENOUGH: f64 = 3.2;
    let low = fold(text);
    if low.starts_with('/') || low.chars().count() < 15 {
        return None;
    }
    let query: Vec<String> = words(&low).into_iter().filter(|w| w.len() >= 3 && !STOP.contains(&w.as_str())).collect();
    let shelf = load(skills_dir);
    let skills: Vec<&Arc<Skill>> = shelf.skills.iter().filter(|s| !s.manual_only).collect();
    let mut totals = vec![(0.0, 0usize); skills.len()];
    for word in &query {
        let hits: Vec<f64> = skills.iter().map(|s| (1.5 * best(word, &s.name_words)).max(best(word, &s.summary_words))).collect();
        let weight = rarity(hits.len(), hits.iter().filter(|h| **h > 0.0).count());
        for (total, hit) in totals.iter_mut().zip(hits).filter(|(_, hit)| *hit > 0.0) {
            total.0 += weight * hit;
            total.1 += 1;
        }
    }
    let top = (0..skills.len()).filter(|i| totals[*i].1 >= 2).max_by(|a, b| totals[*a].0.total_cmp(&totals[*b].0).then(b.cmp(a)))?;
    // Birkaç becerilik klasörde her sözcük "yaygın" görünür; eşik beceri sayısıyla ölçeklenir.
    let scale = rarity(skills.len(), 1) / rarity(30, 1);
    (totals[top].0 >= ENOUGH * scale).then(|| skills[top].name.clone())
}

// ---- Okuma ----

/// Uzun metnin başı ve kalanın nereden okunacağı.
fn page(text: &str, max_chars: usize, path: &Path) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let end = text.char_indices().nth(max_chars).map_or(text.len(), |(i, _)| i);
    let end = text[..end].rfind('\n').map_or(end, |i| i + 1);
    let shown = text[..end].lines().count();
    let path = path.to_string_lossy().replace('\\', "/");
    format!(
        "{}\n\n[CUT: lines 1-{shown} of {} shown. Continue with read_file(path=\"{path}\", start_line={})]",
        text[..end].trim_end(), text.lines().count(), shown + 1
    )
}

/// Becerinin `SKILL.md` dışındaki dosyaları, klasöre göreli yollarla.
fn sub_files(dir: &Path) -> Vec<String> {
    const MAX_FILES: usize = 40;
    let mut found = Vec::new();
    let mut open = vec![(dir.to_path_buf(), String::new(), 0)];
    while let Some((at, prefix, depth)) = open.pop() {
        for entry in fs::read_dir(at).into_iter().flatten().flatten() {
            let (Ok(name), Ok(kind)) = (entry.file_name().into_string(), entry.file_type()) else { continue };
            if name.starts_with(['.', '_']) || name.starts_with("test_") || name.eq_ignore_ascii_case("SKILL.md") {
                continue;
            }
            if kind.is_dir() && depth < 3 {
                open.push((entry.path(), format!("{prefix}{name}/"), depth + 1));
            } else if kind.is_file() {
                found.push(format!("{prefix}{name}"));
            }
        }
    }
    found.sort();
    if found.len() > MAX_FILES {
        let more = found.len() - MAX_FILES;
        found.truncate(MAX_FILES);
        found.push(format!("... (+{more})"));
    }
    found
}

fn skill_text(skill: &Skill, max_chars: usize) -> String {
    let text = resolve_skill_dir(skill.content.trim_start_matches('\u{feff}'), &skill.dir);
    let mut text = page(&text, max_chars, &skill.md);
    let files = sub_files(&skill.dir);
    if !files.is_empty() {
        text.push_str(&format!("\n\n[SUB-FILES: {} — use read_skill(name, file) to inspect]", files.join(", ")));
    }
    text
}

/// `read_skill` aracının cevabı: becerinin kendisi ya da `file` verilmişse o dosyası.
pub fn read_skill(skills_dir: &Path, name: &str, file: &str, max_chars: usize) -> Result<String, String> {
    let name = name.trim().trim_start_matches('@');
    if !is_valid_skill_name(&fold(name)) {
        return Err(format!("invalid skill name ({name})"));
    }
    let Some(skill) = find(skills_dir, name) else {
        if let Some((_, why)) = load(skills_dir).skipped.iter().find(|(n, _)| n == name) {
            return Err(format!("skill not readable ({name}): {why}"));
        }
        let (near, _) = search_skills(skills_dir, &name.replace(['-', '_'], " "), 5);
        let near: Vec<&str> = near.iter().filter_map(|s| s["name"].as_str()).collect();
        let hint = if near.is_empty() { "search_skills lists all skills".into() } else { format!("closest: {}", near.join(", ")) };
        return Err(format!("no skill named {name}; {hint}"));
    };
    if file.is_empty() || file.eq_ignore_ascii_case("SKILL.md") {
        return Ok(skill_text(&skill, max_chars));
    }
    let path = safe_resolve_under(&skill.dir, file).ok_or_else(|| format!("invalid sub-file path ({file})"))?;
    let meta = fs::symlink_metadata(&path).map_err(|_| format!("no such sub-file ({file}); files: {}", sub_files(&skill.dir).join(", ")))?;
    if !meta.is_file() {
        return Err(format!("sub-file is not a regular file ({file})"));
    }
    if meta.len() > MAX_SKILL_BYTES as u64 {
        return Err(format!("sub-file exceeds {} KB limit ({file})", MAX_SKILL_BYTES / 1024));
    }
    let text = fs::read_to_string(&path).map_err(|e| format!("read failed ({file}): {e}"))?;
    Ok(page(&resolve_skill_dir(&text, &skill.dir), max_chars, &path))
}

/// Satır içi ters tırnaklı kod parçalarını çıkarır.
fn without_inline_code(line: &str) -> String {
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
fn mentions_in(line: &str) -> Vec<&str> {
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

/// Kaydetme, silme ve geçmiş aynı anda ilerlemez; iki kayıt birbirinin önceki hâlini ya da sürümünü atlamaz.
fn write_lock() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// Becerinin saklanan eski hâllerinin klasörü. Becerilerle birlikte paketlenmesin diye `veri/` altındadır.
pub fn skill_history_dir(skills_dir: &Path, name: &str) -> PathBuf {
    skills_dir.parent().unwrap_or(skills_dir).join("veri").join("beceri-gecmisi").join(name.to_ascii_lowercase())
}

/// `<an>.md` eski metin, `<an>` silinmiş klasör; en yeni önce.
fn versions_in(dir: &Path) -> Vec<(u64, PathBuf)> {
    let stamp = |p: &Path| p.file_stem()?.to_str()?.parse().ok();
    let mut found: Vec<(u64, PathBuf)> =
        fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| Some((stamp(&e.path())?, e.path()))).collect();
    found.sort_by_key(|(ms, _)| std::cmp::Reverse(*ms));
    found
}

fn new_version_path(skills_dir: &Path, name: &str, ext: &str) -> io::Result<PathBuf> {
    let dir = skill_history_dir(skills_dir, name);
    fs::create_dir_all(&dir)?;
    let mut ms = now_ms().max(versions_in(&dir).first().map_or(0, |(ms, _)| ms + 1));
    while dir.join(format!("{ms}{ext}")).exists() {
        ms += 1;
    }
    Ok(dir.join(format!("{ms}{ext}")))
}

/// Fazla sürümleri ve süresi dolmuş silinmiş becerileri atar. Hata önemli değildir, sonraki kayıtta yinelenir.
fn forget_old(skills_dir: &Path, name: &str) {
    let remove = |path: &Path| if path.is_dir() { fs::remove_dir_all(path) } else { fs::remove_file(path) };
    for (_, path) in versions_in(&skill_history_dir(skills_dir, name)).into_iter().skip(MAX_VERSIONS) {
        let _ = remove(&path);
    }
    let limit = now_ms().saturating_sub(DELETED_KEPT.as_millis() as u64);
    let Some(root) = skill_history_dir(skills_dir, name).parent().map(Path::to_path_buf) else { return };
    for entry in fs::read_dir(root).into_iter().flatten().flatten() {
        let alive = skills_dir.join(entry.file_name()).is_dir();
        let old = versions_in(&entry.path());
        if !alive && old.first().is_none_or(|(ms, _)| *ms < limit) {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

fn skill_dir(skills_dir: &Path, name: &str) -> Result<PathBuf, &'static str> {
    if !is_valid_skill_name(name) {
        return Err(INVALID_NAME);
    }
    safe_resolve_under(skills_dir, name).filter(|d| d != skills_dir).ok_or(INVALID_NAME)
}

fn write_skill(skills_dir: &Path, name: &str, content: &str) -> Result<(), String> {
    if !is_valid_skill_name(name) {
        return Err("Geçersiz beceri adı (yalnızca a-z, 0-9, '-' ve '_'; en fazla 64 karakter)".to_string());
    }
    if content.trim().is_empty() {
        return Err("Beceri içeriği boş olamaz".to_string());
    }
    if content.len() > MAX_SKILL_BYTES {
        return Err(format!("Beceri içeriği en fazla {} KB olabilir", MAX_SKILL_BYTES / 1024));
    }
    let dir = skill_dir(skills_dir, name)?;
    let is_link = |p: &Path| fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink());
    let md = dir.join("SKILL.md");
    if is_link(&dir) || is_link(&md) {
        return Err("Bağlantı (symlink) olan beceriye yazılamaz".to_string());
    }
    match fs::read(&md) {
        Ok(old) if old == content.as_bytes() => return Ok(()),
        Ok(old) => {
            new_version_path(skills_dir, name, ".md")
                .and_then(|path| minus_core::write_atomic(&path, &old))
                .map_err(|e| format!("Becerinin önceki hâli saklanamadı, kaydedilmedi: {e}"))?;
            forget_old(skills_dir, name);
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("Becerinin önceki hâli okunamadı, kaydedilmedi: {e}")),
    }
    minus_core::write_atomic(&md, content.as_bytes()).map_err(|e| format!("Beceri kaydedilemedi: {e}"))
}

/// Beceriyi olduğu gibi kaydeder; değişen dosyanın önceki hâli geçmişe alınır.
pub fn save_skill(skills_dir: &Path, name: &str, content: &str) -> Result<(), String> {
    let _lock = write_lock();
    write_skill(skills_dir, name.trim(), content)
}

/// Beceriyi klasörüyle birlikte geçmişe taşır. Taşıma tek adımdır: dosyası kullanımda olan beceri yarım silinmez.
/// `false`: böyle bir beceri yoktu.
pub fn delete_skill(skills_dir: &Path, name: &str) -> Result<bool, &'static str> {
    let name = name.trim();
    let _lock = write_lock();
    let dir = skill_dir(skills_dir, name)?;
    let meta = match fs::symlink_metadata(&dir) {
        Ok(meta) => meta,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(_) => return Err("Beceri dizini okunamadı"),
    };
    if meta.file_type().is_symlink() {
        fs::remove_dir(&dir).or_else(|_| fs::remove_file(&dir)).map_err(|_| "Beceri bağlantısı silinemedi")?;
        return Ok(true);
    }
    if !meta.is_dir() {
        return Ok(false);
    }
    let to = new_version_path(skills_dir, name, "").map_err(|_| "Becerinin son hâli saklanamadı, silinmedi")?;
    fs::rename(&dir, &to).map_err(|_| "Beceri silinemedi (dosyaları kullanımda olabilir)")?;
    forget_old(skills_dir, name);
    Ok(true)
}

/// `create_skill` sonucu.
#[derive(Debug)]
pub struct WrittenSkill {
    pub name: String,
    pub version: String,
    /// Aynı adlı beceri vardı; önceki hâli geçmişte.
    pub updated: bool,
    /// Diske yazılan metin.
    pub content: String,
}

/// Ajanın yazdığı beceri: ad klasör adına çevrilir, YAML başlığı tamamlanır, sürüm ilerler. Aynı adlı beceri
/// güncellenirken verilmeyen açıklama ve bilinmeyen başlık alanları korunur.
pub fn create_skill(skills_dir: &Path, raw_name: &str, description: &str, content: &str) -> Result<WrittenSkill, String> {
    let name = skill_slug(raw_name);
    let content = content.trim();
    if !is_valid_skill_name(&name) || content.is_empty() {
        return Err("create_skill için geçerli name ve content gerekli.".to_string());
    }
    let _lock = write_lock();
    let md = skill_dir(skills_dir, &name)?.join("SKILL.md");
    let old = match fs::read_to_string(&md) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("Var olan beceri okunamadı, değiştirilmedi: {e}")),
    };
    let old_yaml = old.as_deref().and_then(split_frontmatter).map_or("", |(yaml, _)| yaml);
    let (new_yaml, body) = split_frontmatter(content).unwrap_or(("", content));
    let version = version_of(new_yaml).unwrap_or_else(|| match &old {
        Some(_) => next_version(&version_of(old_yaml).unwrap_or_else(|| "1.0".into())),
        None => "1.0".into(),
    });
    let text_of = |yaml: &str| extract_skill_description(&format!("---\n{yaml}\n---\n"));
    let description = [text_of(new_yaml), one_line(description), text_of(old_yaml)].into_iter().find(|d| !d.is_empty()).unwrap_or_else(|| name.clone());
    let keep = if new_yaml.is_empty() { old_yaml } else { new_yaml };
    let full = format!("{}\n{}\n", build_frontmatter(&name, &clip(&description, MAX_DESCRIPTION_CHARS), &version, keep), body.trim());
    write_skill(skills_dir, &name, &full)?;
    Ok(WrittenSkill { name, version, updated: old.is_some(), content: full })
}

// ---- arac-index.db kopyası ----

/// `arac-index.db` içindeki `beceriler` ve `beceri_fts` tablolarını tek işlemde günceller.
pub fn upsert_skill_index(arac_index_db: &Path, name: &str, skill_md_path: &Path, content: &str) -> Result<(), String> {
    let (name, summary) = (name.trim(), extract_skill_description(content));
    with_db_write(arac_index_db, |conn| {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS beceriler(ad TEXT PRIMARY KEY, yol TEXT, ozet TEXT, icerik TEXT, ekler TEXT DEFAULT '');\
             CREATE VIRTUAL TABLE IF NOT EXISTS beceri_fts USING fts5(ad UNINDEXED, ozet, icerik);",
        )?;
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO beceriler (ad, yol, ozet, icerik, ekler) VALUES (?1, ?2, ?3, ?4, '[]') \
             ON CONFLICT(ad) DO UPDATE SET yol = excluded.yol, ozet = excluded.ozet, icerik = excluded.icerik",
            params![name, skill_md_path.to_string_lossy(), summary, content],
        )?;
        tx.execute("DELETE FROM beceri_fts WHERE ad = ?1", [name])?;
        tx.execute("INSERT INTO beceri_fts (ad, ozet, icerik) VALUES (?1, ?2, ?3)", params![name, summary, content])?;
        tx.commit()
    })
}

/// Beceriyi `arac-index.db` tablolarından siler; tablo ya da dosya yoksa yapılacak iş yoktur.
pub fn delete_skill_index(arac_index_db: &Path, name: &str) -> Result<(), String> {
    if !arac_index_db.exists() {
        return Ok(());
    }
    with_db_write(arac_index_db, |conn| {
        let tx = conn.transaction()?;
        for table in ["beceriler", "beceri_fts"] {
            if table_exists(&tx, table) {
                tx.execute(&format!("DELETE FROM {table} WHERE ad = ?1"), [name.trim()])?;
            }
        }
        tx.commit()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(PathBuf);

    impl Dir {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("minus_beceri_{tag}_{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(dir.join("beceriler")).unwrap();
            Self(dir)
        }

        fn skills(&self) -> PathBuf {
            self.0.join("beceriler")
        }

        fn put(&self, name: &str, text: &str) {
            fs::create_dir_all(self.skills().join(name)).unwrap();
            fs::write(self.skills().join(name).join("SKILL.md"), text).unwrap();
        }

        fn text(&self, name: &str) -> String {
            fs::read_to_string(self.skills().join(name).join("SKILL.md")).unwrap()
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn found(dir: &Path, query: &str) -> Vec<String> {
        search_skills(dir, query, 25).0.iter().filter_map(|s| s["name"].as_str().map(str::to_string)).collect()
    }

    fn shipped() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../data/beceriler")
    }

    #[test]
    fn descriptions_follow_yaml_and_survive_common_mistakes() {
        let of = |yaml: &str| extract_skill_description(&format!("---\nname: x\n{yaml}\n---\n# Gövde\n"));
        assert_eq!(of("description: >\n  PDF okur,\n  form doldurur."), "PDF okur, form doldurur.");
        assert_eq!(of("description: |-\n  Bir\n  iki"), "Bir iki");
        assert_eq!(of("description:\n  Alt satırda\n  başlayan"), "Alt satırda başlayan");
        assert_eq!(of(r#"description: "Tırnak \"içinde\" \u011f""#), "Tırnak \"içinde\" ğ");
        assert_eq!(of("description: 'it''s'"), "it's");
        assert_eq!(of("description: Sayfa açar # not"), "Sayfa açar");
        assert_eq!(of("description: Web: sayfa açar"), "Web: sayfa açar", "geçersiz YAML'da değer satırdan alınır");
        assert_eq!(of("metadata:\n  description: iç alan"), "");
        assert_eq!(extract_skill_description("---\ndescription: kapanmamış\n# Gövde"), "");
        assert_eq!(extract_skill_description("--- çizgi ---\ndescription: x\n---\n"), "");
    }

    #[test]
    fn names_become_safe_folder_names() {
        for (raw, slug) in [
            ("İleri Güvenlik!", "ileri-guvenlik"), ("IŞIK ÜSTÜ", "isik-ustu"), ("Çalışma_Örneği 2026!", "calisma_ornegi-2026"),
            ("  a -- b  ", "a-b"), ("../../x", "x"), ("???", ""),
        ] {
            assert_eq!(skill_slug(raw), slug);
        }
        assert!(skill_slug(&"uzun ad ".repeat(30)).len() <= 64);
        for bad in ["con", "NUL", "com1", "a/b", "..", ".gizli", "-a", "a b", "ü"] {
            assert!(!is_valid_skill_name(bad), "{bad}");
        }
    }

    #[test]
    fn updating_a_skill_keeps_its_description_fields_version_line_and_old_text() {
        let d = Dir::new("guncelle");
        d.put("Notlar", "x");
        d.put("rapor", "---\nname: rapor\ndescription: Aylık rapor yazar\nlicense: MIT\nallowed-tools: [powershell, read_file]\nmetadata:\n  author: servet\n  version: 1.10.9\n---\n# Eski gövde\n");
        let w = create_skill(&d.skills(), "Rapor", "", "# Yeni gövde").unwrap();
        assert!(w.updated);
        assert_eq!(w.version, "1.10.10");
        let text = d.text("rapor");
        assert_eq!(text, w.content);
        assert_eq!(extract_skill_description(&text), "Aylık rapor yazar");
        for kept in ["license: MIT", "allowed-tools: [powershell, read_file]", "author: \"servet\"", "version: \"1.10.10\"", "# Yeni gövde"] {
            assert!(text.contains(kept), "{kept}\n{text}");
        }
        assert!(!text.contains("Eski gövde"));
        let old = versions_in(&skill_history_dir(&d.skills(), "rapor"));
        assert_eq!(old.len(), 1);
        assert!(fs::read_to_string(&old[0].1).unwrap().contains("Eski gövde"));

        // Kendi başlığıyla gelen metne eksik sürüm yazılır: bildirilen sürüm dosyadakiyle aynıdır.
        let w = create_skill(&d.skills(), "rapor", "", "---\nname: baska-ad\ndescription: Yeni tanım\n---\n# Üçüncü").unwrap();
        assert_eq!(w.version, "1.10.11");
        assert_eq!(version_of(split_frontmatter(&d.text("rapor")).unwrap().0).as_deref(), Some("1.10.11"));
        assert!(d.text("rapor").starts_with("---\nname: rapor\n"), "ad klasörle aynı olmalı");

        // `---` ile başlayan ama başlık olmayan gövde bütünüyle korunur, açıklama kaybolmaz.
        let w = create_skill(&d.skills(), "cizgili", "Çizgiyle başlar", "---\n# Başlık\nmetin").unwrap();
        assert_eq!(extract_skill_description(&w.content), "Çizgiyle başlar");
        assert!(w.content.contains("# Başlık\nmetin"));
    }

    #[test]
    fn a_deleted_skill_can_be_recovered_and_history_is_bounded() {
        let d = Dir::new("sil");
        d.put("ornek", "# Örnek");
        fs::create_dir_all(d.skills().join("ornek/scripts")).unwrap();
        fs::write(d.skills().join("ornek/scripts/a.py"), "print(1)").unwrap();
        assert_eq!(delete_skill(&d.skills(), "ornek"), Ok(true));
        assert_eq!(delete_skill(&d.skills(), "ornek"), Ok(false));
        assert!(list_skills(&d.skills()).is_empty());
        let kept = versions_in(&skill_history_dir(&d.skills(), "ornek"));
        assert_eq!(fs::read_to_string(kept[0].1.join("scripts/a.py")).unwrap(), "print(1)");

        for i in 0..MAX_VERSIONS + 5 {
            save_skill(&d.skills(), "sik", &format!("# {i}")).unwrap();
        }
        assert_eq!(versions_in(&skill_history_dir(&d.skills(), "sik")).len(), MAX_VERSIONS);
        save_skill(&d.skills(), "sik", &format!("# {}", MAX_VERSIONS + 4)).unwrap();
        assert_eq!(versions_in(&skill_history_dir(&d.skills(), "sik")).len(), MAX_VERSIONS, "aynı metin sürüm açmaz");

        // Süresi dolmuş silinmiş beceri atılır, yaşayan becerinin geçmişi kalır.
        let expired = skill_history_dir(&d.skills(), "eski");
        fs::create_dir_all(expired.join("1000")).unwrap();
        save_skill(&d.skills(), "sik", "# son").unwrap();
        assert!(!expired.exists());
        assert!(skill_history_dir(&d.skills(), "ornek").exists());
    }

    #[test]
    fn simultaneous_updates_lose_no_version() {
        let d = Dir::new("es");
        d.put("ortak", "---\nname: ortak\ndescription: ortak\nmetadata:\n  version: \"1.0\"\n---\n# ilk\n");
        std::thread::scope(|s| {
            for i in 0..8 {
                let dir = d.skills();
                s.spawn(move || create_skill(&dir, "ortak", "", &format!("# {i}")).unwrap());
            }
        });
        assert!(d.text("ortak").contains("version: \"1.8\""), "{}", d.text("ortak"));
        assert_eq!(versions_in(&skill_history_dir(&d.skills(), "ortak")).len(), 8);
    }

    #[test]
    fn search_ranks_words_in_any_order_and_ignores_turkish_letters_and_endings() {
        let d = Dir::new("ara");
        d.put("guvenlik-kontrolu", "---\ndescription: Defender, güvenlik duvarı, açık portlar\n---\n# Gövde");
        d.put("docker-yonetimi", "---\ndescription: Docker konteynerleri ve log inceleme\n---\n# Gövde\ngüvenlik");
        d.put("github-is", "---\ndescription: Repo yönetimi\n---\n# Gövde");
        assert_eq!(found(&d.skills(), "GÜVENLİĞİ kontrol")[0], "guvenlik-kontrolu");
        assert_eq!(found(&d.skills(), "log docker"), ["docker-yonetimi"]);
        assert_eq!(found(&d.skills(), "konteynerlerim")[0], "docker-yonetimi");
        assert_eq!(found(&d.skills(), "hub"), ["github-is"], "sözcük ortası da bulunur");
        assert!(found(&d.skills(), "kuantum").is_empty());
        let (rows, total) = search_skills(&d.skills(), "  ", 2);
        assert_eq!((rows.len(), total), (2, 3));
    }

    #[test]
    fn shipped_skills_are_suggested_for_everyday_sentences() {
        for (text, name) in [
            ("bilgisayarımda virüs var mı, güvenlik durumunu kontrol et", "guvenlik-kontrolu"),
            ("bilgisayarım çok yavaşladı, neden bu kadar yavaş bir bakar mısın", "sistem-durumu"),
            ("rust projemde borrow checker hatası var, cargo derlenmiyor", "rust-gelistirme"),
            ("indirilenler klasörümü türüne göre düzenle", "dosya-duzenleme"),
            ("oyun için savaş müziği üret", "uretim"),
            ("sözleşmedeki firma adını değiştir, değişiklikleri izle modunda göster", "belge-uretimi"),
            ("bütçe tablosuna grafik ve toplam formülü ekle", "belge-uretimi"),
            ("menü açılırken yumuşak bir geçiş animasyonu olsun", "arayuz-tasarimi"),
            ("goblin karakterime koşma animasyonu ekle", "animasyon"),
            ("yerel sunucuyu başlat ve sitenin çalıştığını dene", "web-testi"),
            ("şu web sayfasını aç, formu doldur ve gönder", "tarayici-otomasyon"),
        ] {
            assert_eq!(suggest_skill(&shipped(), text).as_deref(), Some(name), "{text}");
        }
        for text in ["bugün hava nasıl olacak istanbul için söyler misin", "kedim sürekli miyavlıyor sebebi ne olabilir", "merhaba nasılsın, bugün biraz sohbet edelim mi"] {
            assert_eq!(suggest_skill(&shipped(), text), None, "{text}");
        }
    }

    #[test]
    fn mentions_accept_turkish_suffixes_and_reject_addresses() {
        let d = Dir::new("cagri");
        d.put("kodlama", "# Kodlama");
        d.put("Benim_Aracim", "# Araç");
        let of = |text: &str| resolve_skill_mentions(text, &d.skills()).into_iter().map(|(n, _)| n).collect::<Vec<_>>();
        for text in ["@kodlama'yı kullan", "@kodlama’yla yap", "@Kodlama: başla", "(@kodlama)", "**@kodlama**", "bak,@kodlama.", "@kodlama\u{2026}"] {
            assert_eq!(of(text), ["kodlama"], "{text}");
        }
        assert_eq!(of("@benim_aracim ve @kodlama, @kodlama"), ["Benim_Aracim", "kodlama"]);
        for text in ["ali@kodlama", "@kodlama.com", "@kodlama/core", "https://x.y/@kodlama", "`@kodlama`", "~~~\n@kodlama\n~~~", "@kodlamaci", "@"] {
            assert!(of(text).is_empty(), "{text}");
        }
    }

    #[test]
    fn a_skill_over_the_budget_is_cut_not_dropped() {
        let d = Dir::new("butce");
        d.put("buyuk", &format!("# Büyük\n{}", "satır metni\n".repeat(4000)));
        d.put("kucuk", "# Küçük");
        let got = resolve_skill_mentions("@buyuk ve @kucuk", &d.skills());
        assert_eq!(got.len(), 2);
        assert!(got[0].1.chars().count() < MENTION_BUDGET_CHARS + 400);
        assert!(got[0].1.contains("CUT: lines 1-") && got[0].1.contains("buyuk/SKILL.md"), "{}", &got[0].1[got[0].1.len() - 300..]);
        assert!(got[1].1.contains("read_skill(name=\"kucuk\")"));
    }

    #[test]
    fn reading_lists_every_helper_file_and_tells_where_to_continue() {
        let d = Dir::new("oku");
        d.put("uretim", "# Üretim\n`python \"${CLAUDE_SKILL_DIR}/uret.py\"`");
        let at = d.skills().join("uretim");
        fs::create_dir_all(at.join("sablonlar/ic")).unwrap();
        fs::create_dir_all(at.join("__pycache__")).unwrap();
        for file in ["uret.py", "test_uret.py", "sablonlar/a.py", "sablonlar/ic/b.txt", "__pycache__/c.pyc"] {
            fs::write(at.join(file), "x\n".repeat(50)).unwrap();
        }
        let text = read_skill(&d.skills(), "Üretim", "", 16_000).unwrap();
        assert!(text.contains("[SUB-FILES: sablonlar/a.py, sablonlar/ic/b.txt, uret.py —"), "{text}");
        assert!(text.contains(&format!("{}/uret.py", at.to_string_lossy().replace('\\', "/"))));
        let cut = read_skill(&d.skills(), "uretim", "uret.py", 21).unwrap();
        assert!(cut.contains("lines 1-10 of 50") && cut.contains("start_line=11"), "{cut}");
        assert!(read_skill(&d.skills(), "uretim", "../../gizli", 100).is_err());
        assert!(read_skill(&d.skills(), "uretim", "yok.py", 100).unwrap_err().contains("sablonlar/a.py"));
        assert!(read_skill(&d.skills(), "uretimm", "", 100).unwrap_err().contains("uretim"));
    }

    #[test]
    fn the_catalog_shortens_descriptions_before_dropping_skills() {
        let d = Dir::new("katalog");
        for i in 0..20 {
            d.put(&format!("beceri-{i:02}"), &format!("---\ndescription: {}\n---\n", "uzun açıklama ".repeat(20)));
        }
        d.put("gizli", "---\ndescription: elle çağrılır\ndisable-model-invocation: true\n---\n");
        let full = build_skill_catalog(&d.skills(), 20_000);
        assert!(full.contains(&"uzun açıklama ".repeat(20).trim_end().to_string()) && !full.contains("gizli"));
        let short = build_skill_catalog(&d.skills(), 2_000);
        assert!(short.chars().count() <= 2_000 && short.contains("beceri-19") && !short.contains("search_skills"), "{short}");
        let tight = build_skill_catalog(&d.skills(), 400);
        assert!(tight.chars().count() <= 400 && tight.contains("beceri daha; search_skills ile ara"), "{tight}");
        assert_eq!(resolve_skill_mentions("@gizli", &d.skills()).len(), 1);
    }

    #[test]
    fn edits_on_disk_are_seen_and_unusable_folders_are_named() {
        let d = Dir::new("tara");
        d.put("bir", "---\ndescription: ilk\n---\n");
        assert_eq!(list_skills(&d.skills())[0]["description"], "ilk");
        d.put("bir", "---\ndescription: ikinci\n---\n");
        d.put("iki", "# İki");
        fs::create_dir_all(d.skills().join("bos")).unwrap();
        d.put("bozuk", "");
        fs::write(d.skills().join("bozuk/SKILL.md"), [0xff, 0xfe, 0x00]).unwrap();
        d.put("türkçe ad", "# x");
        assert_eq!(list_skills(&d.skills()).iter().map(|s| s["description"].as_str().unwrap()).collect::<Vec<_>>(), ["ikinci", ""]);
        let skipped = skipped_skills(&d.skills());
        assert_eq!(skipped.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["bos", "bozuk", "türkçe ad"]);
        fs::remove_dir_all(d.skills().join("iki")).unwrap();
        assert!(resolve_skill_mentions("@iki", &d.skills()).is_empty());
        assert_eq!(list_skills(&d.skills()).len(), 1);
    }

    #[test]
    fn shipped_skill_files_are_valid_and_name_only_real_tools() {
        let skills = list_skills(&shipped());
        assert!(skills.len() >= 30);
        assert!(skipped_skills(&shipped()).is_empty());
        for skill in &skills {
            let (name, text) = (skill["name"].as_str().unwrap(), skill["content"].as_str().unwrap());
            let (yaml, body) = split_frontmatter(text).unwrap();
            let meta: Map<String, Value> = serde_saphyr::from_str(yaml).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(meta["name"], name);
            let length = meta["description"].as_str().unwrap().chars().count();
            assert!((20..=MAX_DESCRIPTION_CHARS).contains(&length), "{name}");
            for gone in ["arac_yardim", "mcp_cagir", "add_memory", "search_tool(", "add_tool", "KOD GONDERILMEDI", "DERLEME HATASI", "unity_ac.ps1"] {
                assert!(!body.contains(gone), "{name}: {gone}");
            }
            for (at, _) in body.match_indices("python ") {
                assert!(!body[at..].starts_with("python ${"), "{name}: yol tırnaksız, boşluklu klasörde çalışmaz");
            }
            for part in body.split("${CLAUDE_SKILL_DIR}/").skip(1) {
                let file = part.split(['"', '`', ' ']).next().unwrap();
                assert!(shipped().join(name).join(file).is_file(), "{name}: {file}");
            }
            for part in body.split("file=\"").skip(1) {
                let file = part.split('"').next().unwrap();
                assert!(read_skill(&shipped(), name, file, 16_000).is_ok_and(|t| !t.contains("[CUT:")), "{name}: {file} tek seferde okunmalı");
            }
        }
        assert!(!build_skill_catalog(&shipped(), 6000).contains('…'), "açıklamaların tamamı kataloğa sığmalı");
    }
}

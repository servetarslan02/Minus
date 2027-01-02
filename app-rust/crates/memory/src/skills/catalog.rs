//! Becerileri yükler, listeler, arar ve okutur.

use minus_core::Locked as _;
use super::*;

pub(super) struct Skill {
    pub(super) name: String,
    pub(super) dir: PathBuf,
    pub(super) md: PathBuf,
    pub(super) stamp: (Option<SystemTime>, u64),
    pub(super) content: String,
    pub(super) description: String,
    /// Katalogda görünen tek satır: açıklama, yoksa gövdenin ilk satırı.
    pub(super) summary: String,
    /// `disable-model-invocation: true`: yalnızca kullanıcı `@ad` ile çağırır.
    pub(super) manual_only: bool,
    pub(super) name_words: Vec<String>,
    pub(super) summary_words: Vec<String>,
    /// Aksansız tam metin ve sözcükleri; ilk aramada hazırlanır.
    pub(super) body: OnceLock<(String, Vec<String>)>,
}

impl Skill {
    pub(super) fn new(name: String, dir: PathBuf, md: PathBuf, stamp: (Option<SystemTime>, u64), content: String) -> Self {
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

    pub(super) fn body(&self) -> &(String, Vec<String>) {
        self.body.get_or_init(|| {
            let folded = fold(&self.content);
            let list = words(&folded);
            (folded, list)
        })
    }
}

#[derive(Default)]
pub(super) struct Shelf {
    pub(super) skills: Vec<Arc<Skill>>,
    /// Klasörü olup kullanılamayan beceriler ve nedeni.
    pub(super) skipped: Vec<(String, String)>,
}

pub(super) fn shelves() -> MutexGuard<'static, HashMap<PathBuf, Arc<Shelf>>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, Arc<Shelf>>>> = OnceLock::new();
    CACHE.get_or_init(Mutex::default).locked()
}

/// Becerinin `SKILL.md` dosyasına bakar; değişmediyse eldeki kaydı döner (`true`).
pub(super) fn open_skill(old: &Shelf, name: &str, dir: PathBuf) -> Result<(Arc<Skill>, bool), String> {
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
pub(super) fn load(skills_dir: &Path) -> Arc<Shelf> {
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
pub(super) fn find(skills_dir: &Path, name: &str) -> Option<Arc<Skill>> {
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
pub(super) fn likeness(query: &str, word: &str) -> f64 {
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

pub(super) fn best(query: &str, list: &[String]) -> f64 {
    list.iter().map(|w| likeness(query, w)).fold(0.0, f64::max)
}

/// Az beceride geçen sözcük daha ayırt edicidir.
pub(super) fn rarity(total: usize, matching: usize) -> f64 {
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
pub(super) fn page(text: &str, max_chars: usize, path: &Path) -> String {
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
pub(super) fn sub_files(dir: &Path) -> Vec<String> {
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

pub(super) fn skill_text(skill: &Skill, max_chars: usize) -> String {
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

//! Projede sembol arar ve benzerini önerir.

use minus_core::Locked as _;
use super::*;
use minus_core::text::edit_distance;

/// Tek dosyadaki semboller, satır sırasıyla.
pub fn outline(file: &Path) -> Result<Arc<[Symbol]>, String> {
    let lang = Lang::from_path(file).ok_or("supported files: .rs .py .js .jsx .ts .tsx .cs .go; use read_file for others")?;
    cached_symbols(file, lang, tick())
}

/// Kod dosyalarını paralel gezer. `.gitignore` uygulanır; gizli, üretilmiş ve bağ olan klasörlere girilmez.
pub(super) fn scan<T: Send>(root: &Path, blocked: &(dyn Fn(&Path) -> bool + Sync), each: &(dyn Fn(&Path, Lang) -> Vec<T> + Sync)) -> Result<Found<T>, String> {
    if !root.exists() {
        return Err(format!("path not found: {}", root.display()));
    }
    let (items, complete, started) = (Mutex::new(Vec::new()), AtomicBool::new(true), Instant::now());
    let mut walk = WalkBuilder::new(root);
    walk.git_global(false).require_git(false).filter_entry(|entry| {
        let skip = entry.file_type().is_some_and(|t| t.is_dir()) && SKIP_DIRS.iter().any(|s| entry.file_name().eq_ignore_ascii_case(s));
        entry.depth() == 0 || !skip
    });
    walk.build_parallel().run(|| {
        Box::new(|entry| {
            if started.elapsed() > SCAN_BUDGET {
                complete.store(false, Ordering::Relaxed);
                return WalkState::Quit;
            }
            let Ok(entry) = entry else { return WalkState::Continue };
            let path = entry.path();
            if entry.file_type().is_some_and(|t| t.is_file())
                && let Some(lang) = Lang::from_path(path)
                && !blocked(path)
            {
                let mut found = each(path, lang);
                if !found.is_empty() {
                    items.locked().append(&mut found);
                }
            }
            WalkState::Continue
        })
    });
    Ok(Found { items: items.into_inner().unwrap_or_else(|e| e.into_inner()), complete: complete.into_inner() })
}

/// Kök altındaki bütün semboller, dosya ve satır sırasıyla.
pub fn list_all_symbols(root: &Path, blocked: &(dyn Fn(&Path) -> bool + Sync)) -> Result<Found<Symbol>, String> {
    let now = tick();
    let mut all = scan(root, blocked, &|path, lang| cached_symbols(path, lang, now).map(|s| s.to_vec()).unwrap_or_default())?;
    all.items.sort_by(|a, b| a.file.cmp(&b.file).then(a.line.cmp(&b.line)));
    Ok(all)
}

/// Aranan ada yakınlık: harfi harfine aynı, harf büyüklüğü farklı, ad başı, ad içi. Küçük olan öndedir.
pub fn closeness(symbol: &Symbol, name: &str, folded: &str) -> Option<u8> {
    if symbol.name == name {
        Some(0)
    } else if symbol.folded == folded {
        Some(1)
    } else if symbol.folded.starts_with(folded) {
        Some(2)
    } else {
        symbol.folded.contains(folded).then_some(3)
    }
}

/// Ada göre tanım arar; en yakın olan öndedir.
pub fn find_symbol(root: &Path, name: &str, blocked: &(dyn Fn(&Path) -> bool + Sync)) -> Result<Found<Symbol>, String> {
    let name = name.trim();
    let folded = normalize_tr_lower(name);
    if folded.is_empty() {
        return Err("name is empty".into());
    }
    let now = tick();
    let mut found = scan(root, blocked, &|path, lang| {
        let symbols = cached_symbols(path, lang, now).unwrap_or_else(|_| Arc::new([]));
        symbols.iter().filter_map(|s| Some((closeness(s, name, &folded)?, s.clone()))).collect()
    })?;
    found.items.sort_by(|(ta, a), (tb, b)| ta.cmp(tb).then(a.name.len().cmp(&b.name.len())).then_with(|| a.file.cmp(&b.file)).then(a.line.cmp(&b.line)));
    Ok(Found { items: found.items.into_iter().map(|(_, s)| s).collect(), complete: found.complete })
}

/// Adın kodda geçtiği yerler, tanımı önde. Harfi harfine aynı ad hiç yoksa harf büyüklüğü önemsenmez.
pub fn find_references(root: &Path, name: &str, blocked: &(dyn Fn(&Path) -> bool + Sync)) -> Result<Found<Reference>, String> {
    let name = name.trim().trim_start_matches('#');
    let folded = normalize_tr_lower(name);
    if folded.is_empty() {
        return Err("name is empty".into());
    }
    let search = |mentions: &(dyn Fn(&str) -> bool + Sync), same: &(dyn Fn(&str) -> bool + Sync)| {
        scan(root, blocked, &|path, lang| {
            let source = stamp_of(path).and_then(|_| read_source(path)).unwrap_or_default();
            // Adın hiç geçmediği dosya ayrıştırılmaz.
            if mentions(&source) { references_in(path, lang, &source, same).unwrap_or_default() } else { Vec::new() }
        })
    };
    let mut found = search(&|source| source.contains(name), &|word| word == name)?;
    if found.items.is_empty() && found.complete {
        found = search(&|source| normalize_tr_lower(source).contains(&folded), &|word| normalize_tr_lower(word) == folded)?;
    }
    found.items.sort_by(|a, b| b.is_definition.cmp(&a.is_definition).then_with(|| a.file.cmp(&b.file)).then(a.line.cmp(&b.line)).then(a.column.cmp(&b.column)));
    Ok(found)
}

/// Bulunamayan ad için yazılışı en yakın tanımlar.
pub fn suggest_symbols(root: &Path, name: &str, count: usize, blocked: &(dyn Fn(&Path) -> bool + Sync)) -> Vec<String> {
    let folded = normalize_tr_lower(name.trim());
    let Ok(all) = list_all_symbols(root, blocked) else { return Vec::new() };
    let mut seen = HashSet::new();
    let mut scored: Vec<(usize, &str)> = all.items.iter().filter(|s| seen.insert(s.name.as_str())).map(|s| (edit_distance(&folded, &s.folded), s.name.as_str())).collect();
    scored.sort_unstable();
    scored.into_iter().take(count).map(|(_, n)| n.to_string()).collect()
}

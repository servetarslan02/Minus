//! Dosya adıyla arar ve listeler.

use minus_core::Locked as _;
use super::*;

/// Kök olarak açıkça verilmedikçe gezilmeyen ağır/üretilmiş klasörler.
pub(super) const SKIP_DIRS: &[&str] = &[
    ".git", "target", "node_modules", "_arsiv", "dist", "ui-dist", "build", "out", "pkg", ".next",
    "coverage", ".venv", "venv", "__pycache__", "logs", "yedekler",
];

pub(super) const SKIP_EXTS: &[&str] = &[
    "exe", "dll", "pdb", "so", "dylib", "lib", "a", "o", "obj", "rlib", "rmeta", "gguf", "bin", "onnx",
    "safetensors", "pt", "pth", "db", "sqlite", "sqlite3", "wal", "shm", "png", "jpg", "jpeg", "gif", "webp",
    "bmp", "ico", "mp3", "wav", "ogg", "flac", "mp4", "mkv", "avi", "mov", "webm", "zip", "tar", "gz", "7z",
    "rar", "zst", "xz", "wasm", "ttf", "otf", "woff", "woff2", "eot", "class", "jar", "pyc", "pyo", "docx",
    "xlsx", "pptx", "pdf", "lock", "map",
];

/// Değişiklik listesi tek başına gezilirken komutu en çok bu kadar bekletir.
pub(crate) const FOLDER_STATE_BUDGET: Duration = Duration::from_millis(150);

pub(super) fn walker(root: &Path, respect_ignore: bool, blocked: PathFilter) -> WalkBuilder {
    let mut wb = WalkBuilder::new(root);
    wb.hidden(false)
        .ignore(respect_ignore)
        .git_ignore(respect_ignore)
        .git_exclude(respect_ignore)
        .git_global(false)
        .parents(respect_ignore)
        .follow_links(false)
        .threads(std::thread::available_parallelism().map(|n| n.get().min(8)).unwrap_or(4))
        .filter_entry(move |e| {
            if e.depth() == 0 {
                return true;
            }
            let name = e.file_name().to_string_lossy();
            if e.file_type().is_some_and(|t| t.is_dir())
                && (SKIP_DIRS.contains(&name.as_ref()) || (name.starts_with('.') && name != ".github"))
            {
                return false;
            }
            !blocked(e.path())
        });
    wb
}

/// Bir gezmenin iki kullanıcıya verdiği listeler; sınırını aşanınki `None` olur.
#[derive(Default)]
pub struct Listing {
    /// `text_files` ile aynı: geri alma bunu kullanır.
    pub text: Option<Vec<(PathBuf, u64, SystemTime)>>,
    /// `folder_state` ile aynı: değişiklik listesi bunu kullanır.
    pub all: Option<FolderState>,
}

/// `text_files` ile `folder_state` sonuçlarını klasörü bir kez gezerek verir. İkisinin yok sayma kuralları yalnız üst
/// klasörden gelen kurallarda ve git deposu olmayan yerdeki `.gitignore` dosyasında ayrılır; orada ayrı ayrı gezilir.
pub fn list_once(root: &Path, max_text: usize, max_all: usize, patience: Duration, blocked: PathFilter) -> Listing {
    let deadline = Instant::now() + patience;
    let apart = |text| Listing { text, all: folder_state(root, max_all, FOLDER_STATE_BUDGET) };
    let inherited = root.ancestors().skip(1).any(|d| [".gitignore", ".ignore", ".git/info/exclude"].iter().any(|f| d.join(f).exists()));
    if inherited {
        return apart(text_files(root, max_text, deadline, blocked));
    }
    let in_git = root.ancestors().any(|d| d.join(".git").exists());
    let skipped_for_text = |name: &str| SKIP_DIRS.contains(&name) || (name.starts_with('.') && name != ".github");
    let (text_over, all_over) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
    let (stopped, failed, own_rules) = (AtomicBool::new(false), AtomicBool::new(false), AtomicBool::new(false));
    let (text, all) = (Mutex::new(Vec::new()), Mutex::new(FolderState::new()));
    // Klasörün hangi listeye girdiği. Klasör süzgeçten içindekilerden önce geçer.
    let folders: Arc<RwLock<HashMap<PathBuf, (bool, bool)>>> = Arc::new(RwLock::new(HashMap::from([(root.to_path_buf(), (true, true))])));
    let flags_of = |folders: &RwLock<HashMap<PathBuf, (bool, bool)>>, path: &Path| {
        path.parent().and_then(|p| folders.read().unwrap_or_else(|e| e.into_inner()).get(p).copied()).unwrap_or((false, false))
    };
    let mut wb = walker(root, true, blocked.clone());
    let (no_text, no_all, filter_blocked, seen) = (text_over.clone(), all_over.clone(), blocked.clone(), folders.clone());
    wb.filter_entry(move |e| {
        if e.depth() == 0 || !e.file_type().is_some_and(|t| t.is_dir()) {
            return true;
        }
        let name = e.file_name().to_string_lossy();
        let (text_dir, all_dir) = flags_of(&seen, e.path());
        let for_text = text_dir && !no_text.load(Ordering::Relaxed) && !skipped_for_text(&name) && !filter_blocked(e.path());
        let for_all = all_dir && !no_all.load(Ordering::Relaxed) && !FOLDER_STATE_SKIPS.contains(&name.as_ref()) && !is_hidden(e);
        if for_text || for_all {
            seen.write().unwrap_or_else(|e| e.into_inner()).insert(e.path().to_path_buf(), (for_text, for_all));
        }
        for_text || for_all
    });
    wb.build_parallel().run(|| {
        let (text, all, text_over, all_over, stopped, failed, own_rules, blocked, folders) = (&text, &all, &text_over, &all_over, &stopped, &failed, &own_rules, &blocked, &folders);
        Box::new(move |entry| {
            if Instant::now() >= deadline {
                stopped.store(true, Ordering::Relaxed);
                return WalkState::Quit;
            }
            let Ok(entry) = entry else {
                failed.store(true, Ordering::Relaxed);
                return WalkState::Continue;
            };
            if !entry.file_type().is_some_and(|t| t.is_file()) {
                return WalkState::Continue;
            }
            let (path, name) = (entry.path(), entry.file_name().to_string_lossy());
            if !in_git && name == ".gitignore" {
                own_rules.store(true, Ordering::Relaxed);
            }
            let (text_dir, all_dir) = flags_of(folders, path);
            let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
            let for_text = text_dir && (ext == "lock" || !SKIP_EXTS.contains(&ext.as_str())) && !blocked(path);
            let for_all = all_dir && !is_hidden(&entry);
            if (for_text || for_all) && let Ok(meta) = entry.metadata() {
                let (size, modified) = (meta.len(), meta.modified().unwrap_or(SystemTime::UNIX_EPOCH));
                if for_text && !text_over.load(Ordering::Relaxed) {
                    let mut list = text.locked();
                    if list.len() >= max_text { text_over.store(true, Ordering::Relaxed) } else { list.push((path.to_path_buf(), size, modified)) }
                }
                if for_all && !all_over.load(Ordering::Relaxed) {
                    let mut list = all.locked();
                    if list.len() >= max_all { all_over.store(true, Ordering::Relaxed) } else { list.insert(path.to_path_buf(), (size, modified)); }
                }
            }
            if text_over.load(Ordering::Relaxed) && all_over.load(Ordering::Relaxed) { WalkState::Quit } else { WalkState::Continue }
        })
    });
    let on = |flag: &AtomicBool| flag.load(Ordering::Relaxed);
    let text = (!on(&stopped) && !on(&text_over)).then(|| text.into_inner().unwrap_or_else(|e| e.into_inner()));
    if on(&own_rules) {
        return apart(text);
    }
    Listing { text, all: (!on(&stopped) && !on(&failed) && !on(&all_over)).then(|| all.into_inner().unwrap_or_else(|e| e.into_inner())) }
}

/// `ignore` kutusunun gizli dosya ölçüsü: noktayla başlayan ad ya da Windows'un gizli işareti. Bilgi, gezmenin
/// getirdiğinden okunur; her dosya için diske gitmek gezmeyi kat kat yavaşlatır.
pub(super) fn is_hidden(entry: &ignore::DirEntry) -> bool {
    if entry.file_name().to_string_lossy().starts_with('.') {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        entry.metadata().is_ok_and(|m| m.file_attributes() & 2 != 0)
    }
    #[cfg(not(windows))]
    false
}

/// Ada/glob'a göre dosya ve klasör bulur; en son değişen önce gelir.
pub fn find_files(root: &Path, workspace: &Path, pattern: &str, max_results: usize, blocked: PathFilter) -> Result<String, String> {
    let is_glob = pattern.contains(['*', '?', '[', '{']);
    let pat = if is_glob { pattern.to_string() } else { format!("*{}*", pattern.trim()) };
    let glob = GlobFilter::new(&pat)?;
    let timed_out = AtomicBool::new(false);
    let run = |respect: bool| {
        let found: Mutex<Vec<(PathBuf, SystemTime, Option<u64>)>> = Mutex::new(Vec::new());
        let deadline = Instant::now() + SEARCH_DEADLINE;
        walker(root, respect, blocked.clone()).build_parallel().run(|| {
            let (found, glob, timed_out) = (&found, &glob, &timed_out);
            Box::new(move |entry| {
                if Instant::now() >= deadline {
                    timed_out.store(true, Ordering::Relaxed);
                    return WalkState::Quit;
                }
                let Ok(entry) = entry else { return WalkState::Continue };
                if entry.depth() == 0 || !glob.is_match(entry.path(), root) {
                    return WalkState::Continue;
                }
                let is_dir = entry.file_type().is_some_and(|t| t.is_dir());
                if let Ok(meta) = entry.metadata() {
                    let when = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                    found.locked().push((
                        entry.path().to_path_buf(),
                        when,
                        (!is_dir).then_some(meta.len()),
                    ));
                }
                WalkState::Continue
            })
        });
        found.into_inner().unwrap_or_else(|e| e.into_inner())
    };
    let mut found = run(true);
    if found.is_empty() {
        found = run(false);
    }
    let timed_out = timed_out.load(Ordering::Relaxed);
    let partial = if timed_out { "[UYARI: 15 sn sınırına ulaşıldı, klasörün tamamı taranamadı; daha dar path ver.]\n" } else { "" };
    if found.is_empty() {
        return Ok(format!("Dosya bulunamadı: {pattern}\n{partial}").trim_end().to_string());
    }
    found.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let total = found.len();
    let mut out = String::new();
    for (p, _, size) in found.iter().take(max_results) {
        let shown = display_path(p, workspace);
        match size {
            Some(s) => out.push_str(&format!("{shown}\t{s}\n")),
            None => out.push_str(&format!("{shown}\\\n")),
        }
    }
    if total > max_results {
        out.push_str(&format!("[{total} sonuçtan ilk {max_results} gösterildi; deseni veya path'i daralt.]\n"));
    }
    out.push_str(partial);
    Ok(out)
}

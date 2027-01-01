//! ripgrep motoru (grep-searcher + grep-regex + ignore + globset) üzerinde dosya içi arama ve ada göre dosya bulma.
//! Harici süreç açmaz; paralel gezinir, `.gitignore` kurallarına uyar, UTF-16 (BOM) dosyaları çözer.

use globset::{GlobBuilder, GlobMatcher};
use grep_matcher::{LineTerminator, Matcher};
use grep_regex::{RegexMatcher, RegexMatcherBuilder};
use grep_searcher::{BinaryDetection, Searcher, SearcherBuilder, Sink, SinkContext, SinkMatch};
use crate::file_watch::{folder_state, FolderState, SKIP_DIRS as FOLDER_STATE_SKIPS};
use ignore::{WalkBuilder, WalkState};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime};

pub type PathFilter = Arc<dyn Fn(&Path) -> bool + Send + Sync>;

/// Kök olarak açıkça verilmedikçe gezilmeyen ağır/üretilmiş klasörler.
const SKIP_DIRS: &[&str] = &[
    ".git", "target", "node_modules", "_arsiv", "dist", "ui-dist", "build", "out", "pkg", ".next",
    "coverage", ".venv", "venv", "__pycache__", "logs", "yedekler",
];
const SKIP_EXTS: &[&str] = &[
    "exe", "dll", "pdb", "so", "dylib", "lib", "a", "o", "obj", "rlib", "rmeta", "gguf", "bin", "onnx",
    "safetensors", "pt", "pth", "db", "sqlite", "sqlite3", "wal", "shm", "png", "jpg", "jpeg", "gif", "webp",
    "bmp", "ico", "mp3", "wav", "ogg", "flac", "mp4", "mkv", "avi", "mov", "webm", "zip", "tar", "gz", "7z",
    "rar", "zst", "xz", "wasm", "ttf", "otf", "woff", "woff2", "eot", "class", "jar", "pyc", "pyo", "docx",
    "xlsx", "pptx", "pdf", "lock", "map",
];
/// Bundan küçük dosyalar belleğe alınır ve kodlamasına bakılır; büyükler akışla aranır.
const MAX_LOADED_BYTES: u64 = 10 * 1024 * 1024;
pub const MAX_SEARCHED_BYTES: u64 = 512 * 1024 * 1024;
const MAX_LINE_CHARS: usize = 300;
const SEARCH_DEADLINE: Duration = Duration::from_secs(15);
/// Değişiklik listesi tek başına gezilirken komutu en çok bu kadar bekletir.
pub(crate) const FOLDER_STATE_BUDGET: Duration = Duration::from_millis(150);

fn is_dotless_i(c: char) -> bool {
    matches!(c, 'i' | 'ı' | 'I' | 'İ')
}

/// Türkçe i/ı/I/İ harflerini birbirine denk sayan desen üretir (geri kalan harfler `(?i)` ile eşleşir).
fn fold_turkish_i(pattern: &str) -> String {
    let chars: Vec<char> = pattern.chars().collect();
    let mut out = String::with_capacity(pattern.len() + 16);
    let mut i = 0usize;
    let mut in_class = false;
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' {
            out.push(c);
            i += 1;
            if let Some(&n) = chars.get(i) {
                out.push(n);
                i += 1;
                if matches!(n, 'p' | 'P' | 'x' | 'u' | 'U') && chars.get(i) == Some(&'{') {
                    while let Some(&k) = chars.get(i) {
                        out.push(k);
                        i += 1;
                        if k == '}' {
                            break;
                        }
                    }
                }
            }
            continue;
        }
        if in_class {
            let ranged = chars.get(i + 1) == Some(&'-') || (i > 0 && chars[i - 1] == '-');
            if is_dotless_i(c) && !ranged {
                out.push_str("iıIİ");
            } else {
                out.push(c);
                in_class = c != ']';
            }
            i += 1;
            continue;
        }
        if c == '[' {
            in_class = true;
            out.push(c);
            i += 1;
            while matches!(chars.get(i), Some('^')) || (chars.get(i) == Some(&']') && matches!(chars[i - 1], '[' | '^')) {
                out.push(chars[i]);
                i += 1;
            }
            continue;
        }
        if c == '(' && chars.get(i + 1) == Some(&'?') {
            // Bayrak veya adlandırılmış grup başlığı: olduğu gibi geçir.
            while let Some(&k) = chars.get(i) {
                out.push(k);
                i += 1;
                if matches!(k, ':' | ')' | '>') {
                    break;
                }
            }
            continue;
        }
        if is_dotless_i(c) {
            out.push_str("[iıIİ]");
        } else {
            out.push(c);
        }
        i += 1;
    }
    out
}

fn escape_literal(q: &str) -> String {
    let mut out = String::with_capacity(q.len() + 8);
    for c in q.chars() {
        if matches!(
            c,
            '\\' | '.' | '+' | '*' | '?' | '(' | ')' | '|' | '[' | ']' | '{' | '}' | '^' | '$' | '#' | '&' | '-' | '~'
        ) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn looks_like_regex(q: &str) -> bool {
    let b = q.as_bytes();
    if q.contains('|') || q.starts_with('^') || (q.ends_with('$') && q.len() > 1) {
        return true;
    }
    b.windows(2).any(|w| {
        (w[0] == b'\\' && !w[1].is_ascii_alphanumeric() && w[1] != b'\\')
            || (w[0] == b'\\' && matches!(w[1], b'd' | b'D' | b'w' | b'W' | b's' | b'S' | b'b'))
            || (matches!(w[0], b'.' | b']' | b')') && matches!(w[1], b'*' | b'+' | b'?'))
    })
}

#[derive(Clone)]
pub struct LineMatcher {
    inner: RegexMatcher,
}

impl LineMatcher {
    /// `regex: None` iken sorgu regex gibi görünüyorsa regex, değilse düz metin olarak derlenir.
    pub fn compile(query: &str, regex: Option<bool>) -> Result<Self, String> {
        let build = |pat: &str| {
            RegexMatcherBuilder::new()
                .case_insensitive(true)
                .multi_line(true)
                .crlf(true)
                .build(&fold_turkish_i(pat))
        };
        let literal = escape_literal(query);
        if !regex.unwrap_or_else(|| looks_like_regex(query)) {
            return build(&literal).map(|inner| Self { inner }).map_err(|e| e.to_string());
        }
        match build(query) {
            Ok(inner) if regex == Some(true) => Ok(Self { inner }),
            // `a || b` gibi kod, regex sayılınca boş metinle, yani her satırla eşleşirdi.
            Ok(inner) if !inner.is_match(b"").unwrap_or(true) => {
                // Tahmin yanlış olabilir (`arr[0]+1`): metnin kendisi de aranır.
                Ok(Self { inner: build(&format!("(?:{query})|{literal}")).unwrap_or(inner) })
            }
            Err(e) if regex == Some(true) => Err(format!("Geçersiz regex: {e}")),
            // Otomatik algılamada bozuk regex (ör. `foo(|`) düz metin sayılır.
            _ => build(&literal).map(|inner| Self { inner }).map_err(|e| e.to_string()),
        }
    }
}

struct Collect<'a> {
    lines: &'a mut Vec<String>,
    matches: usize,
    limit: usize,
}

impl Collect<'_> {
    fn push(&mut self, no: Option<u64>, sep: char, bytes: &[u8]) {
        let text = String::from_utf8_lossy(bytes);
        let text = text.trim_end();
        let mut shown: String = text.chars().take(MAX_LINE_CHARS).collect();
        if shown.len() < text.len() {
            shown.push('…');
        }
        self.lines.push(format!("{}{sep} {shown}", no.unwrap_or(0)));
    }
}

impl Sink for Collect<'_> {
    type Error = std::io::Error;
    fn matched(&mut self, _s: &Searcher, m: &SinkMatch<'_>) -> Result<bool, Self::Error> {
        self.push(m.line_number(), ':', m.bytes());
        self.matches += 1;
        Ok(self.matches < self.limit)
    }
    fn context(&mut self, _s: &Searcher, c: &SinkContext<'_>) -> Result<bool, Self::Error> {
        self.push(c.line_number(), '-', c.bytes());
        Ok(true)
    }
    fn context_break(&mut self, _s: &Searcher) -> Result<bool, Self::Error> {
        self.lines.push("--".to_string());
        Ok(true)
    }
}

fn searcher(context: usize) -> Searcher {
    SearcherBuilder::new()
        .line_number(true)
        .line_terminator(LineTerminator::crlf())
        .before_context(context)
        .after_context(context)
        .binary_detection(BinaryDetection::quit(0))
        .build()
}

/// Bellekteki metinde (ör. PDF'ten çıkarılmış) arar; `(satırlar, eşleşme sayısı)` döner.
pub fn search_text(matcher: &LineMatcher, text: &str, context: usize, limit: usize) -> (Vec<String>, usize) {
    let mut lines = Vec::new();
    let mut sink = Collect { lines: &mut lines, matches: 0, limit: limit.max(1) };
    let _ = searcher(context).search_slice(&matcher.inner, text.as_bytes(), &mut sink);
    let n = sink.matches;
    (lines, n)
}

/// Art arda dosya arar; arayıcı ve okuma tamponu dosyalar arasında yeniden kullanılır.
pub struct FileSearcher {
    searcher: Searcher,
    buffer: Vec<u8>,
}

impl FileSearcher {
    pub fn new(context: usize) -> Self {
        Self { searcher: searcher(context), buffer: Vec::new() }
    }

    /// UTF-8 olmayan küçük dosya (Not Defteri'nin eski "ANSI" kaydı) Windows-1254 sayılır.
    pub fn search(&mut self, matcher: &LineMatcher, path: &Path, size: u64, limit: usize) -> std::io::Result<(Vec<String>, usize)> {
        let mut lines = Vec::new();
        let mut sink = Collect { lines: &mut lines, matches: 0, limit: limit.max(1) };
        let mut file = std::fs::File::open(path)?;
        if size > MAX_LOADED_BYTES {
            self.searcher.search_file(&matcher.inner, &file, &mut sink)?;
        } else {
            // Boyut bilindiği için tek okuma yeter; `read_to_end` her dosyada üç sistem çağrısı daha yapardı.
            self.buffer.resize(size as usize, 0);
            let mut filled = 0;
            while filled < self.buffer.len() {
                match std::io::Read::read(&mut file, &mut self.buffer[filled..])? {
                    0 => break,
                    n => filled += n,
                }
            }
            let bytes = &self.buffer[..filled];
            let marked = bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]);
            if marked || std::str::from_utf8(bytes).is_ok() || bytes.contains(&0) {
                self.searcher.search_slice(&matcher.inner, bytes, &mut sink)?;
            } else {
                let text = encoding_rs::WINDOWS_1254.decode_without_bom_handling(bytes).0;
                self.searcher.search_slice(&matcher.inner, text.as_bytes(), &mut sink)?;
            }
        }
        let n = sink.matches;
        Ok((lines, n))
    }
}

/// `\\?\` önekini atar ve mümkünse yolu çalışma alanına göreli yazar.
pub fn display_path(path: &Path, workspace: &Path) -> String {
    let clean = |p: &Path| p.to_string_lossy().trim_start_matches(r"\\?\").to_string();
    let inside = |p: &str, w: &str| {
        let head = p.get(..w.len()).filter(|_| !w.is_empty())?;
        (head.eq_ignore_ascii_case(w) && p[w.len()..].starts_with('\\')).then(|| p[w.len() + 1..].to_string())
    };
    let p = clean(path);
    // Klasör kısa adla (`RUNNER~1`) ya da bağlantı üzerinden verilmişse arama sonucu gerçek yolu taşır.
    inside(&p, &clean(workspace))
        .or_else(|| inside(&p, &clean(&workspace.canonicalize().ok()?)))
        .unwrap_or(p)
}

fn walker(root: &Path, respect_ignore: bool, blocked: PathFilter) -> WalkBuilder {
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

pub struct GlobFilter {
    matcher: GlobMatcher,
    whole_path: bool,
}

impl GlobFilter {
    pub fn new(pattern: &str) -> Result<Self, String> {
        let pat = pattern.trim().replace('\\', "/");
        let pat = pat.trim_start_matches("./");
        let matcher = GlobBuilder::new(pat)
            .case_insensitive(true)
            .literal_separator(pat.contains('/'))
            .build()
            .map_err(|e| format!("Geçersiz glob '{pattern}': {e}"))?
            .compile_matcher();
        Ok(Self { matcher, whole_path: pat.contains('/') })
    }

    fn is_match(&self, path: &Path, root: &Path) -> bool {
        if self.whole_path {
            let rel = path.strip_prefix(root).unwrap_or(path).to_string_lossy().replace('\\', "/");
            self.matcher.is_match(rel)
        } else {
            path.file_name().is_some_and(|n| self.matcher.is_match(Path::new(n)))
        }
    }
}

pub struct SearchRequest<'a> {
    pub root: &'a Path,
    pub workspace: &'a Path,
    pub matcher: &'a LineMatcher,
    pub ext: Option<&'a str>,
    pub glob: Option<&'a GlobFilter>,
    pub context: usize,
    pub max_results: usize,
    pub files_only: bool,
    pub blocked: PathFilter,
}

#[derive(Default)]
pub struct SearchOutcome {
    pub text: String,
    pub matches: usize,
    pub files: usize,
    pub scanned: usize,
    pub timed_out: bool,
    /// Boyutu sınırı aştığı için aranmayan dosyalar.
    pub too_big: usize,
    /// `.gitignore` kapsamındaki dosyalara ikinci geçişte bakıldı.
    pub used_ignored: bool,
}

pub fn search_dir(req: &SearchRequest<'_>) -> SearchOutcome {
    let first = search_pass(req, true);
    if first.matches > 0 || first.timed_out {
        return first;
    }
    let mut second = search_pass(req, false);
    second.used_ignored = second.matches > 0;
    second
}

fn search_pass(req: &SearchRequest<'_>, respect_ignore: bool) -> SearchOutcome {
    struct FileHit {
        path: PathBuf,
        lines: Vec<String>,
        matches: usize,
    }
    let deadline = Instant::now() + SEARCH_DEADLINE;
    let hits: Mutex<Vec<FileHit>> = Mutex::new(Vec::new());
    let (total, scanned, too_big) = (AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0));
    let timed_out = AtomicBool::new(false);
    // Sıralı ve kararlı sonuç için sınırın üstünde bir miktar toplanır, sonra yola göre kesilir.
    let collect_cap = req.max_results.saturating_mul(4).max(400);

    walker(req.root, respect_ignore, req.blocked.clone()).build_parallel().run(|| {
        let mut files = FileSearcher::new(if req.files_only { 0 } else { req.context });
        let (hits, total, scanned, too_big, timed_out) = (&hits, &total, &scanned, &too_big, &timed_out);
        Box::new(move |entry| {
            if Instant::now() >= deadline {
                timed_out.store(true, Ordering::Relaxed);
                return WalkState::Quit;
            }
            if total.load(Ordering::Relaxed) >= collect_cap {
                return WalkState::Quit;
            }
            let Ok(entry) = entry else { return WalkState::Continue };
            if !entry.file_type().is_some_and(|t| t.is_file()) {
                return WalkState::Continue;
            }
            let path = entry.path();
            let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
            match (req.ext, req.glob) {
                (Some(want), _) if ext != want => return WalkState::Continue,
                (_, Some(g)) if !g.is_match(path, req.root) => return WalkState::Continue,
                (None, None) => {
                    let name = entry.file_name().to_string_lossy();
                    if SKIP_EXTS.contains(&ext.as_str()) || name.ends_with(".min.js") || name.ends_with(".min.css") {
                        return WalkState::Continue;
                    }
                }
                _ => {}
            }
            let size = entry.metadata().map_or(0, |m| m.len());
            if size > MAX_SEARCHED_BYTES {
                too_big.fetch_add(1, Ordering::Relaxed);
            }
            if size == 0 || size > MAX_SEARCHED_BYTES {
                return WalkState::Continue;
            }
            scanned.fetch_add(1, Ordering::Relaxed);
            let limit = if req.files_only { 1 } else { req.max_results };
            let (lines, n) = files.search(req.matcher, path, size, limit).unwrap_or_default();
            if n > 0 {
                total.fetch_add(n, Ordering::Relaxed);
                hits.lock().unwrap_or_else(|e| e.into_inner()).push(FileHit {
                    path: path.to_path_buf(),
                    lines,
                    matches: n,
                });
            }
            WalkState::Continue
        })
    });

    let mut hits = hits.into_inner().unwrap_or_else(|e| e.into_inner());
    hits.sort_by(|a, b| a.path.cmp(&b.path));
    let mut out = SearchOutcome {
        scanned: scanned.load(Ordering::Relaxed),
        too_big: too_big.load(Ordering::Relaxed),
        timed_out: timed_out.load(Ordering::Relaxed),
        files: hits.len(),
        ..Default::default()
    };
    let mut hidden_files = 0usize;
    for h in &hits {
        if out.matches >= req.max_results {
            hidden_files += 1;
            continue;
        }
        out.matches += h.matches;
        out.text.push_str(&display_path(&h.path, req.workspace));
        out.text.push('\n');
        if !req.files_only {
            for l in &h.lines {
                out.text.push_str(l);
                out.text.push('\n');
            }
        }
    }
    if hidden_files > 0 {
        out.text.push_str(&format!(
            "[Sınır: {} eşleşme gösterildi, en az {hidden_files} dosya daha var. path/glob ile daralt veya files_only=true kullan.]\n",
            out.matches
        ));
    } else if out.matches >= req.max_results {
        out.text.push_str(&format!("[Sınır: ilk {} eşleşme gösterildi, daha fazlası olabilir. path/glob ile daralt ya da max_results ver.]\n", out.matches));
    }
    out
}

/// Klasördeki metin dosyaları: yol, boyut, değişme zamanı. Sayı ya da süre aşılırsa `None`.
pub fn text_files(root: &Path, max_files: usize, deadline: Instant, blocked: PathFilter) -> Option<Vec<(PathBuf, u64, SystemTime)>> {
    let found: Mutex<Vec<(PathBuf, u64, SystemTime)>> = Mutex::new(Vec::new());
    let stopped = AtomicBool::new(false);
    walker(root, true, blocked).build_parallel().run(|| {
        let (found, stopped) = (&found, &stopped);
        Box::new(move |entry| {
            if Instant::now() >= deadline {
                stopped.store(true, Ordering::Relaxed);
                return WalkState::Quit;
            }
            let Ok(entry) = entry else { return WalkState::Continue };
            let ext = entry.path().extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
            // Kilit dosyası aranmaz ama komutla bozulabilir.
            if !entry.file_type().is_some_and(|t| t.is_file()) || ext != "lock" && SKIP_EXTS.contains(&ext.as_str()) {
                return WalkState::Continue;
            }
            if let Ok(meta) = entry.metadata() {
                let mut list = found.lock().unwrap_or_else(|e| e.into_inner());
                if list.len() >= max_files {
                    stopped.store(true, Ordering::Relaxed);
                    return WalkState::Quit;
                }
                list.push((entry.path().to_path_buf(), meta.len(), meta.modified().unwrap_or(SystemTime::UNIX_EPOCH)));
            }
            WalkState::Continue
        })
    });
    (!stopped.load(Ordering::Relaxed)).then(|| found.into_inner().unwrap_or_else(|e| e.into_inner()))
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
                    let mut list = text.lock().unwrap_or_else(|e| e.into_inner());
                    if list.len() >= max_text { text_over.store(true, Ordering::Relaxed) } else { list.push((path.to_path_buf(), size, modified)) }
                }
                if for_all && !all_over.load(Ordering::Relaxed) {
                    let mut list = all.lock().unwrap_or_else(|e| e.into_inner());
                    if list.len() >= max_all { all_over.store(true, Ordering::Relaxed) } else { drop(list.insert(path.to_path_buf(), (size, modified))) }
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
fn is_hidden(entry: &ignore::DirEntry) -> bool {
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
                    found.lock().unwrap_or_else(|e| e.into_inner()).push((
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_path_is_relative_even_through_a_link() {
        let root = std::env::temp_dir().join(format!("minus-display-{}", std::process::id()));
        let (real, link) = (root.join("real"), root.join("link"));
        std::fs::create_dir_all(&real).unwrap();
        std::fs::write(real.join("b.txt"), "x").unwrap();
        let made = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(&link).arg(&real).output().unwrap();
        assert!(made.status.success());
        let found = link.join("b.txt").canonicalize().unwrap();
        assert_eq!(display_path(&found, &link), "b.txt");
        assert_eq!(display_path(&found, &real), "b.txt");
        assert!(display_path(&found, Path::new("")).ends_with(r"real\b.txt"));
        std::fs::remove_dir(&link).unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    fn hit(q: &str, re: Option<bool>, text: &str) -> bool {
        search_text(&LineMatcher::compile(q, re).unwrap(), text, 0, 10).1 > 0
    }

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("minus_search_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("src")).unwrap();
        d
    }

    #[test]
    fn matcher_handles_alternation_escapes_literals_and_turkish_i() {
        assert!(hit("engellenmeli|confine", None, "fn resolve_and_confine_fs_path() {}"));
        assert!(!hit("engellenmeli|confine", None, "fn unrelated() {}"));
        assert!(hit(r"fn\s+p[0-2]_\d+", None, "pub fn p1_04_register_child()"));
        assert!(!hit(r"fn\s+p[0-2]_\d+", None, "pub fn p9_99_other()"));
        assert!(hit(r"kill\(pid", None, "libc::kill(pid, 0)"));
        assert!(hit("spawn(", None, "x.spawn(y)"));
        assert!(hit("foo(|", None, "foo(|"));
        assert!(!hit("a|b", Some(false), "only a here"));
        assert!(LineMatcher::compile("(", Some(true)).is_err());
        for (q, t) in [("istanbul", "İSTANBUL"), ("ISPARTA", "ısparta"), ("KIRMIZI", "kirmizi"), ("[a-i]lk|sınır", "SINIR")] {
            assert!(hit(q, None, t), "{q} ~ {t}");
        }
        assert!(hit("test_ok$", None, "test_ok\r\n"));
    }

    #[test]
    fn dir_search_respects_gitignore_then_falls_back_and_blocks_paths() {
        let d = tmp("dir");
        std::fs::create_dir_all(d.join(".git")).unwrap();
        std::fs::write(d.join(".gitignore"), "gizli.txt\n").unwrap();
        std::fs::write(d.join("src/a.rs"), "bir\nHEDEF iki\nuc\n").unwrap();
        std::fs::write(d.join("gizli.txt"), "HEDEF\nYALNIZ_IGNORE\n").unwrap();
        std::fs::write(d.join("sir.json"), "HEDEF\n").unwrap();
        let mut u16le = vec![0xFF, 0xFE];
        "HEDEF utf16\r\n".encode_utf16().for_each(|u| u16le.extend(u.to_le_bytes()));
        std::fs::write(d.join("src/log.txt"), u16le).unwrap();
        let blocked: PathFilter = Arc::new(|p: &Path| p.ends_with("sir.json"));
        let run = |q: &str, files_only: bool, context: usize| {
            let m = LineMatcher::compile(q, None).unwrap();
            search_dir(&SearchRequest {
                root: &d, workspace: &d, matcher: &m, ext: None, glob: None, context, max_results: 50, files_only,
                blocked: blocked.clone(),
            })
        };
        let r = run("hedef", false, 1);
        assert_eq!((r.matches, r.files), (2, 2), "{}", r.text);
        assert!(r.text.contains("src\\a.rs\n1- bir\n2: HEDEF iki\n3- uc\n"), "{}", r.text);
        assert!(!r.text.contains("sir.json") && !r.text.contains("gizli"));
        let ig = run("YALNIZ_IGNORE", true, 0);
        assert!(ig.used_ignored && ig.text.trim() == "gizli.txt", "{}", ig.text);
        let f = find_files(&d, &d, "*.rs", 10, blocked.clone()).unwrap();
        assert!(f.starts_with("src\\a.rs\t"), "{f}");
        assert!(find_files(&d, &d, "src/**/*.txt", 10, blocked.clone()).unwrap().contains("log.txt"));
        assert!(find_files(&d, &d, "sir", 10, blocked).unwrap().contains("bulunamadı"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn pasted_code_is_found_even_when_it_looks_like_a_regex() {
        for code in ["a || b", "arr[0]+1", "f(x)?", "if (a|b) {", "Vec<(u8, u8)>*", "^ağaç$"] {
            assert!(hit(code, None, &format!("  {code}  ")), "{code}");
            assert!(!hit(code, None, "ilgisiz satır"), "{code} her satırla eşleşmemeli");
        }
        assert!(hit("foo|bar", None, "bar") && hit(r"v\d+", None, "v12"));
    }

    #[test]
    fn old_turkish_encoding_and_large_files_are_searched() {
        let d = tmp("kodlama");
        std::fs::write(d.join("eski.txt"), [&encoding_rs::WINDOWS_1254.encode("ilk\r\nşeker ve ığdır\r\n").0[..], b"son"].concat()).unwrap();
        let mut log = "dolgu satırı\n".repeat(900_000);
        log.push_str("BÜYÜK_DOSYA_SONU\n");
        std::fs::write(d.join("buyuk.log"), log).unwrap();
        let run = |q: &str, max_results: usize| {
            let m = LineMatcher::compile(q, None).unwrap();
            search_dir(&SearchRequest {
                root: &d, workspace: &d, matcher: &m, ext: None, glob: None, context: 0, max_results, files_only: false,
                blocked: Arc::new(|_: &Path| false),
            })
        };
        let old = run("Şeker ve IĞDIR", 50);
        assert!(old.text.contains("eski.txt\n2: şeker ve ığdır"), "{}", old.text);
        assert!(run("büyük_dosya_sonu", 50).text.contains("buyuk.log\n900001:"));
        assert!(run("dolgu", 3).text.contains("[Sınır: ilk 3 eşleşme"), "kesilen sonuç söylenir");
        assert!(!run("şeker", 3).text.contains("Sınır"));
        let _ = std::fs::remove_dir_all(&d);
    }
}

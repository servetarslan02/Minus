//! Dosya içinde satır arar.

use minus_core::Locked as _;
use super::*;

pub type PathFilter = Arc<dyn Fn(&Path) -> bool + Send + Sync>;

/// Bundan küçük dosyalar belleğe alınır ve kodlamasına bakılır; büyükler akışla aranır.
pub(super) const MAX_LOADED_BYTES: u64 = 10 * 1024 * 1024;

pub const MAX_SEARCHED_BYTES: u64 = 512 * 1024 * 1024;

pub(super) const MAX_LINE_CHARS: usize = 300;

pub(super) const SEARCH_DEADLINE: Duration = Duration::from_secs(15);

pub(super) struct Collect<'a> {
    pub(super) lines: &'a mut Vec<String>,
    pub(super) matches: usize,
    pub(super) limit: usize,
}

impl Collect<'_> {
    pub(super) fn push(&mut self, no: Option<u64>, sep: char, bytes: &[u8]) {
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

pub(super) fn searcher(context: usize) -> Searcher {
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
    pub(super) searcher: Searcher,
    pub(super) buffer: Vec<u8>,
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

pub struct GlobFilter {
    pub(super) matcher: GlobMatcher,
    pub(super) whole_path: bool,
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

    pub(super) fn is_match(&self, path: &Path, root: &Path) -> bool {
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

pub(super) fn search_pass(req: &SearchRequest<'_>, respect_ignore: bool) -> SearchOutcome {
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
                hits.locked().push(FileHit {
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
                let mut list = found.locked();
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

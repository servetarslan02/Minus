//! Dosyalarda arama aracı.

use super::*;

pub(super) fn search_base(state: &AppState, sid: Option<&str>, args: &Value) -> Result<PathBuf, String> {
    let raw = args.get("path").and_then(|v| v.as_str()).unwrap_or("").trim();
    if raw.is_empty() {
        let ws = session_workspace(state, sid);
        fs::canonicalize(&ws).map_err(|_| {
            format!("Error: this chat's own folder is still empty ({}). To search elsewhere pass 'path' with an absolute folder.", ws.display())
        })
    } else {
        resolve_and_confine_fs_path(state, sid, raw, false)
    }
}

/// `search_files`: ripgrep motoruyla dosya içi arama (tek dosya, klasör ve PDF).
pub(super) fn search_files_tool(state: &AppState, sid: Option<&str>, args: &Value) -> String {
    use minus_tools::search::{FileSearcher, GlobFilter, LineMatcher, MAX_SEARCHED_BYTES, SearchRequest, display_path, search_dir, search_text};
    let query = args.get("query").or_else(|| args.get("pattern")).and_then(|v| v.as_str()).unwrap_or("").trim();
    if query.is_empty() {
        return "Hata: query boş".to_string();
    }
    let workspace = session_workspace(state, sid);
    let regex_opt = args.get("regex").and_then(|v| v.as_bool());
    let matcher = match LineMatcher::compile(query, regex_opt) {
        Ok(m) => m,
        Err(e) => return format!("Hata: {e}"),
    };
    let base = match search_base(state, sid, args) {
        Ok(p) => p,
        Err(e) => return e,
    };
    if !base.exists() {
        return format!("Hata: Yol bulunamadı: {}. find_files ile doğru yolu bul.", shown(&base));
    }
    let context = args
        .get("context_lines")
        .or_else(|| args.get("context"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0)
        .min(10) as usize;
    let max_results = args.get("max_results").and_then(|v| v.as_u64()).unwrap_or(200).clamp(1, 2000) as usize;
    let ext = args
        .get("ext")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().trim_start_matches(['*', '.']).to_ascii_lowercase())
        .filter(|s| !s.is_empty());
    let glob = match args.get("glob").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()) {
        Some(g) => match GlobFilter::new(g) {
            Ok(g) => Some(g),
            Err(e) => return format!("Hata: {e}"),
        },
        None => None,
    };

    let run = |m: &LineMatcher| -> Result<(String, bool, usize), String> {
        if base.is_file() {
            let size = fs::metadata(&base).map_or(0, |meta| meta.len());
            let read_error = |e: std::io::Error| format!("Okuma hatası ({}): {e}", shown(&base));
            let (lines, n) = if is_document(&base) {
                search_text(m, &document_text(&base)?, context, max_results)
            } else if size > MAX_SEARCHED_BYTES {
                return Err(format!("Hata: Dosya aranamayacak kadar büyük ({} MB): {}", size >> 20, shown(&base)));
            } else if size > 64 * 1024 * 1024 {
                FileSearcher::new(context).search(m, &base, size, max_results).map_err(read_error)?
            } else {
                let text = decode_text_bytes(&fs::read(&base).map_err(read_error)?)
                    .ok_or_else(|| format!("Hata: İkili (binary) dosyada aranamaz: {}", shown(&base)))?;
                search_text(m, &text, context, max_results)
            };
            let mut out = String::new();
            if n > 0 {
                out = format!("{}\n{}\n", display_path(&base, &workspace), lines.join("\n"));
                if n >= max_results {
                    out.push_str(&format!("[Sınır: ilk {n} eşleşme gösterildi.]\n"));
                }
            }
            return Ok((out, false, 1));
        }
        if let Some(kind @ ("pdf" | "docx")) = ext.as_deref() {
            return Ok((search_documents_in_dir(&workspace, &base, kind, m, context, max_results), false, 0));
        }
        let r = search_dir(&SearchRequest {
            root: &base,
            workspace: &workspace,
            matcher: m,
            ext: ext.as_deref(),
            glob: glob.as_ref(),
            context,
            max_results,
            files_only: args.get("files_only").and_then(|v| v.as_bool()).unwrap_or(false),
            blocked: protected_path_filter(),
        });
        let mut text = r.text;
        if r.used_ignored {
            text.push_str("[Not: eşleşmeler .gitignore kapsamındaki dosyalarda bulundu.]\n");
        }
        if r.too_big > 0 && !text.is_empty() {
            text.push_str(&format!("[Not: {} dosya {} MB'tan büyük olduğu için aranmadı.]\n", r.too_big, MAX_SEARCHED_BYTES >> 20));
        }
        Ok((text, r.timed_out, r.scanned))
    };

    let mut res = run(&matcher);
    // grep alışkanlığıyla yazılmış `a\|b` hiç eşleşmezse `a|b` olarak bir kez daha dene.
    if matches!(&res, Ok((t, _, _)) if t.is_empty())
        && query.contains("\\|")
        && regex_opt != Some(false)
        && let Ok(alt) = LineMatcher::compile(&query.replace("\\|", "|"), Some(true))
    {
        res = run(&alt);
    }
    search_answer(res, query, &base, &workspace)
}

fn search_answer(res: Result<(String, bool, usize), String>, query: &str, base: &std::path::Path, workspace: &std::path::Path) -> String {
    match res {
        Err(e) => e,
        Ok((t, true, scanned)) if t.is_empty() => format!(
            "Arama 15 sn sınırında durdu ({scanned} dosya tarandı), eşleşme bulunamadı: {query}. Daha dar path, ext veya glob ver."
        ),
        Ok((t, _, scanned)) if t.is_empty() => format!("Eşleşme bulunamadı: {query} ({scanned} dosya tarandı)"),
        Ok((mut t, timed_out, _)) => {
            if timed_out {
                t.push_str("[UYARI: 15 sn sınırına ulaşıldı; sonuçlar kısmi.]\n");
            }
            if let Some(hint) = code_hint(&t, query, base, workspace) {
                t.push_str(&hint);
            }
            t
        }
    }
}

/// Aranan şey bir kod adıysa tanımının tam satır aralığı, tek dosyadaki işlev listesiyse kısa yolu.
pub(super) fn code_hint(found: &str, query: &str, base: &Path, workspace: &Path) -> Option<String> {
    const DEFINES: &[&str] = &["fn", "def", "class", "struct", "enum", "trait", "interface", "function", "func", "type", "record"];
    let words = |s: &str| s.split(|c: char| !c.is_alphanumeric() && c != '_').filter(|w| !w.is_empty()).map(String::from).collect::<Vec<_>>();
    let asked = words(query);
    if asked.len() != 1 || asked[0] != query {
        let lists_code = asked.iter().any(|w| DEFINES.contains(&w.as_str())) && base.is_file();
        return (lists_code && minus_tools::symbols::outline(base).is_ok())
            .then(|| "[Hint: file_outline (call_expert_tool) lists this file's functions and classes with their line ranges in one call.]\n".to_string());
    }
    let mut file: Option<&str> = None;
    let mut files: Vec<&str> = Vec::new();
    for line in found.lines() {
        match line.split_once(':').filter(|(n, _)| n.trim().parse::<u64>().is_ok()) {
            Some((_, text)) => {
                let defines = words(text).windows(2).any(|w| w[1] == query && DEFINES.contains(&w[0].as_str()));
                if let Some(f) = file.filter(|f| defines && !files.contains(f)) {
                    files.push(f);
                }
            }
            None => file = Some(line.trim()),
        }
    }
    let mut out = String::new();
    for name in files.into_iter().take(3) {
        let symbols = minus_tools::symbols::outline(&workspace.join(name)).unwrap_or_default();
        for s in symbols.iter().filter(|s| *s.name == *query) {
            out.push_str(&format!("[Definition: {name}:{}-{}  {}]\n", s.line, s.end_line, s.signature));
        }
    }
    (!out.is_empty()).then_some(out)
}

//! PDF ve ofis belgelerinden metin çıkarır.

use super::*;

/// `read_file` ve `search_files` için PDF (sayfa numaralı) ve Word metni. Uzun belge sayfa sayfa okunurken
/// ya da art arda aranırken yeniden çözülmesin diye son belgelerin metni bellekte kalır.
pub(super) fn document_text(abs: &Path) -> Result<Arc<str>, String> {
    type Known = (PathBuf, u64, Option<std::time::SystemTime>, Arc<str>);
    static RECENT: std::sync::Mutex<Vec<Known>> = std::sync::Mutex::new(Vec::new());
    const KEPT_DOCUMENTS: usize = 40;
    const KEPT_BYTES: usize = 32 * 1024 * 1024;
    let meta = fs::metadata(abs).map_err(|e| format!("Okuma hatası ({}): {e}", shown(abs)))?;
    let (size, changed) = (meta.len(), meta.modified().ok());
    let recent = || RECENT.locked();
    if let Some((.., text)) = recent().iter().find(|(p, s, t, _)| p == abs && *s == size && *t == changed) {
        return Ok(text.clone());
    }
    let word = abs.extension().is_some_and(|e| e.eq_ignore_ascii_case("docx"));
    let text: Arc<str> = if word { minus_rag::extract_docx_text(abs) } else { minus_rag::extract_pdf_pages(abs) }.map_err(|e| format!("Hata: {e}"))?.into();
    let mut kept = recent();
    kept.retain(|(p, ..)| p != abs);
    kept.push((abs.to_path_buf(), size, changed, text.clone()));
    while kept.len() > KEPT_DOCUMENTS || (kept.len() > 1 && kept.iter().map(|(.., t)| t.len()).sum::<usize>() > KEPT_BYTES) {
        kept.remove(0);
    }
    Ok(text)
}

pub(super) fn is_document(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf") || e.eq_ignore_ascii_case("docx"))
}

pub(super) fn read_pdf_text_with_slice(abs: &Path, start_opt: Option<usize>, end_opt: Option<usize>) -> String {
    const MAX_PDF_BYTES: u64 = 64 * 1024 * 1024;
    if let Ok(meta) = fs::metadata(abs)
        && meta.len() > MAX_PDF_BYTES
    {
        return format!(
            "Hata: Belge çok büyük ({:.1} MB > 64 MB sınırı): {}",
            (meta.len() as f64) / (1024.0 * 1024.0),
            shown(abs)
        );
    }
    let text = match document_text(abs) {
        Ok(t) => t,
        Err(e) => return e,
    };
    let all_lines: Vec<&str> = text.lines().collect();
    let total_lines = all_lines.len();
    if total_lines == 0 {
        return format!("[Belge — 0 satır metin çıkarıldı: {}]", shown(abs));
    }
    let req_s = start_opt.unwrap_or(1).max(1);
    let req_e = end_opt.unwrap_or(total_lines).max(req_s).min(total_lines);
    if req_s > total_lines {
        return format!("[PDF Satır {req_s}..{req_s} / Toplam {total_lines}]\n(istenen başlangıç satırı belgenin sonunu aşıyor)");
    }
    const MAX_READ_CHARS: usize = 64_000;
    let mut out = format!("[PDF Satır {req_s}..{req_e} / Toplam {total_lines}]\n");
    let mut out_chars = out.chars().count();
    let mut shown = 0usize;
    let mut truncated = false;
    for (idx, line) in all_lines[req_s - 1..req_e].iter().enumerate() {
        let formatted = format!("{}: {line}\n", req_s + idx);
        let f_chars = formatted.chars().count();
        if out_chars + f_chars > MAX_READ_CHARS {
            truncated = true;
            break;
        }
        out.push_str(&formatted);
        out_chars += f_chars;
        shown += 1;
    }
    if truncated {
        let next_line = req_s + shown;
        out.push_str(&format!(
            "\n[KESİLDİ: 64.000 karakter sınırı. Devamı için read_file ile start_line={next_line} kullanın.]"
        ));
    }
    out
}

pub(super) fn search_documents_in_dir(
    workspace: &Path,
    base: &Path,
    ext: &str,
    matcher: &minus_tools::search::LineMatcher,
    context: usize,
    max_results: usize,
) -> String {
    let listing =
        minus_tools::search::find_files(base, Path::new(""), &format!("*.{ext}"), 40, protected_path_filter()).unwrap_or_default();
    let mut out = String::new();
    let mut total = 0usize;
    let paths: Vec<PathBuf> = listing.lines().filter_map(|l| l.split_once('\t').map(|(p, _)| PathBuf::from(p))).collect();
    // Belgeler dörderli çözülür; metinleri `document_text` belleğinden okunur.
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..4.min(paths.len()) {
            scope.spawn(|| {
                while let Some(path) = paths.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                    let _ = document_text(path);
                }
            });
        }
    });
    let mut unread = Vec::new();
    for path in &paths {
        if total >= max_results {
            break;
        }
        let Ok(text) = document_text(path) else {
            unread.push(minus_tools::search::display_path(path, workspace));
            continue;
        };
        let (lines, n) = minus_tools::search::search_text(matcher, &text, context, max_results - total);
        if n > 0 {
            total += n;
            out.push_str(&format!(
                "{}\n{}\n",
                minus_tools::search::display_path(path, workspace),
                lines.join("\n")
            ));
        }
    }
    if !unread.is_empty() {
        out.push_str(&format!("[Not: {} belge okunamadı, içlerinde aranmadı: {}]\n", unread.len(), unread.join(", ")));
    }
    if let Some(limit) = listing.lines().find(|l| l.starts_with('[')) {
        out.push_str(&format!("{limit}\n"));
    }
    out
}

//! Büyük araç çıktısını diske alır ve eskilerini siler.

use super::*;

pub(super) fn sanitize_output_slug(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
            out.push(ch);
            if out.len() >= 40 {
                break;
            }
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    let trimmed = out.trim_matches('_');
    if trimmed.is_empty() {
        "tool".to_string()
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
/// Büyük araç/shell çıktılarını `%TEMP%\minus\tool-outputs\` altına kaydedip
/// LLM bağlamına yalnızca kısa baş+son önizleme + dosya yolu referansı döndürür.
/// Diske yazmadan önce API anahtarı / Bearer token gibi sırları redakte eder.
pub fn offload_large_tool_output(
    tool_name: &str,
    call_id: &str,
    raw_output: &str,
    threshold_chars: usize,
    preview_chars: usize,
) -> (String, Option<PathBuf>) {
    offload_large_tool_output_with(tool_name, call_id, raw_output, threshold_chars, |safe| {
        trim_head_tail(safe, preview_chars)
    })
}

/// Eşiği aşan çıktıyı dosyaya yazar; modele `preview` işlevinin ürettiği özeti ve dosya yolunu verir.
pub fn offload_large_tool_output_with(
    tool_name: &str,
    call_id: &str,
    raw_output: &str,
    threshold_chars: usize,
    preview_of: impl Fn(&str) -> String,
) -> (String, Option<PathBuf>) {
    let total_chars = raw_output.chars().count();
    if total_chars <= threshold_chars {
        return (raw_output.to_string(), None);
    }
    let safe_output = crate::redact_compaction_secrets(raw_output);
    let safe_tool = sanitize_output_slug(tool_name);
    let safe_id = sanitize_output_slug(call_id);
    let out_dir = minus_core::minus_temp_dir().join("tool-outputs");
    if let Err(e) = fs::create_dir_all(&out_dir) {
        eprintln!("[minus-context] offload dizini oluşturulamadı ({}): {e}", out_dir.display());
        return (preview_of(&safe_output), None);
    }
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let pid = std::process::id();
    let file_path = out_dir.join(format!("{safe_tool}_{safe_id}_{pid}_{}_{seq}.txt", now_ms()));
    if let Err(e) = fs::write(&file_path, &safe_output) {
        eprintln!("[minus-context] offload dosyası yazılamadı ({}): {e}", file_path.display());
        return (preview_of(&safe_output), None);
    }
    if seq.is_multiple_of(16) {
        prune_old_tool_outputs(&out_dir, 100, 7 * 86_400);
    }
    let total_chars = safe_output.chars().count();
    let total_lines = safe_output.lines().count();
    let preview = preview_of(&safe_output);
    let compact = format!(
        "{preview}\n\n[TAM ÇIKTI DOSYAYA KAYDEDİLDİ: {} ({total_chars} karakter, {total_lines} satır). Detay gerekirse search_files ile içinde ara veya read_file ile oku.]",
        file_path.display()
    );
    (compact, Some(file_path))
}

pub(super) fn prune_old_tool_outputs(out_dir: &std::path::Path, max_files: usize, max_age_secs: u64) {
    let Ok(entries) = fs::read_dir(out_dir) else {
        return;
    };
    let now = std::time::SystemTime::now();
    let mut files: Vec<(PathBuf, std::time::SystemTime)> = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let mtime = entry
            .metadata()
            .and_then(|m| m.modified())
            .unwrap_or(std::time::UNIX_EPOCH);
        if let Ok(age) = now.duration_since(mtime)
            && age.as_secs() > max_age_secs
        {
            let _ = fs::remove_file(&p);
            continue;
        }
        files.push((p, mtime));
    }
    if files.len() > max_files {
        files.sort_by_key(|b| std::cmp::Reverse(b.1));
        for (old_path, _) in files.into_iter().skip(max_files) {
            let _ = fs::remove_file(old_path);
        }
    }
}

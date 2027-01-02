//! `edit_file` ve `write_file` araçları.

use super::*;

pub(super) fn edit_file_tool(state: &AppState, sid: Option<&str>, args: &Value) -> Option<String> {
    Some({
        let p_str = args.get("path").and_then(|v| v.as_str()).unwrap_or("").trim();
        let old_text = args.get("old_text").and_then(|v| v.as_str()).unwrap_or("");
        // Eksik new_text silme sayılmaz; çağrı yarım gelmiş olabilir.
        let Some(new_text) = args.get("new_text").and_then(|v| v.as_str()) else {
            return Some("Hata: new_text verilmedi, dosyaya dokunulmadı. Silmek için new_text: \"\" yaz.".to_string());
        };
        let replace_all = args.get("replace_all").and_then(|v| v.as_bool()).unwrap_or(false);
        if p_str.is_empty() {
            return Some("Hata: path boş".to_string());
        }
        if old_text.is_empty() {
            return Some("Hata: old_text boş".to_string());
        }
        let (abs, existing, encoding) = match read_for_edit(state, sid, p_str) {
            Ok(file) => file,
            Err(e) => return Some(e),
        };
        let (match_spans, match_mode, old_text, new_text) = locate(&existing, old_text, new_text);
        let (old_text, new_text) = (old_text.as_str(), new_text.as_str());
        let count = match_spans.len();
        if count == 0 {
            let diag = build_edit_not_found_diagnostic(&existing, old_text, &abs);
            return Some(diag);
        }
        if count > 1 && !replace_all {
            let line_nums: Vec<String> = match_spans
                .iter()
                .take(8)
                .map(|&(pos, _)| (existing[..pos].bytes().filter(|&b| b == b'\n').count() + 1).to_string())
                .collect();
            return Some(format!(
                "Hata: old_text dosyada {count} kez geçti (Satır: {}); daha fazla çevre satırı (bağlam) ver veya replace_all: true kullan.",
                line_nums.join(", ")
            ));
        }
        let crlf_lines = existing.matches("\r\n").count();
        let file_uses_crlf = crlf_lines * 2 > existing.matches('\n').count();
        // Birebir eşleşmede de satır sonu dosyanınkine uyar; yoksa CRLF dosyaya LF satırlar karışırdı.
        let effective_new_text = if match_mode != EditMatchMode::Exact || file_uses_crlf && !old_text.replace("\r\n", "").contains('\n') {
            normalize_eol_for_file(new_text, file_uses_crlf)
        } else {
            new_text.to_string()
        };
        let new_line_cnt = effective_new_text.lines().count().max(1);
        let affected_spans: &[(usize, usize)] = if replace_all {
            &match_spans
        } else {
            &match_spans[..1]
        };
        let match_lines: Vec<usize> = affected_spans
            .iter()
            .map(|&(pos, _)| existing[..pos].bytes().filter(|&b| b == b'\n').count() + 1)
            .collect();
        let (updated, replacements) = apply_replacements(&existing, affected_spans, match_mode, old_text, &effective_new_text);
        let replaced_count = affected_spans.len();
        let Some(encoded) = encoding.encode(&updated) else {
            return Some("Hata: Yeni metin dosyanın ANSI (Windows-1254) kodlamasında yazılamıyor; dosyayı UTF-8 olarak write_file ile yeniden yaz.".to_string());
        };
        match write_with_history(state, sid, &abs, &encoded) {
            Ok(()) => {
                let syntax_note = hooks::validate_file_syntax(p_str, &updated)
                    .map(|w| format!("\n[UYARI] {w}"))
                    .unwrap_or_default();
                let diff_block = diff_block(&existing, affected_spans, &replacements, &match_lines);
                format!(
                    "Düzenlendi: {} ({}, {replaced_count} değişiklik, {} bayt){syntax_note}{diff_block}",
                    shown(&abs),
                    line_label(&match_lines, new_line_cnt),
                    updated.len()
                )
            }
            Err(e) => format!("Yazma hatası ({}): {e}", shown(&abs)),
        }
    })
}

/// Düzenlenecek dosyayı okur; bağ, aşırı büyük dosya ve metin olmayan içerik reddedilir.
fn read_for_edit(state: &AppState, sid: Option<&str>, p_str: &str) -> Result<(PathBuf, String, TextEncoding), String> {
    let raw_candidate = resolve_fs_tool_path(state, sid, p_str, false);
    if let Ok(sym_meta) = fs::symlink_metadata(&raw_candidate)
        && sym_meta.file_type().is_symlink()
    {
        return Err("Güvenlik engeli: Sembolik bağ (symlink) düzenlenemez.".to_string());
    }
    let abs = resolve_and_confine_fs_path(state, sid, p_str, false)?;
    if let Ok(sym_meta) = fs::symlink_metadata(&abs)
        && sym_meta.file_type().is_symlink()
    {
        return Err("Güvenlik engeli: Sembolik bağ (symlink) düzenlenemez.".to_string());
    }
    const MAX_FS_EDIT_BYTES: u64 = 16 * 1024 * 1024;
    if let Ok(meta) = fs::metadata(&abs)
        && meta.len() > MAX_FS_EDIT_BYTES {
            return Err(format!(
                "Hata: Düzenlenecek dosya çok büyük ({:.1} MB > 16 MB sınırı): {}",
                (meta.len() as f64) / (1024.0 * 1024.0),
                shown(&abs)
            ));
        }
    let bytes = match fs::read(&abs) {
        Ok(b) => b,
        Err(e) => return Err(format!("Okuma hatası ({}): {e}", shown(&abs))),
    };
    let Some((existing, encoding)) = TextEncoding::decode(&bytes) else {
        return Err(format!("Hata: Metin dosyası değil, düzenlenemez: {}", shown(&abs)));
    };
    Ok((abs, existing, encoding))
}

/// `old_text` eşleşmeleri; gerekirse satır numaraları atılmış hâliyle. Kullanılan eski ve yeni metni de verir.
fn locate(existing: &str, old_text: &str, new_text: &str) -> (Vec<(usize, usize)>, EditMatchMode, String, String) {
    let (mut match_spans, mut match_mode) = find_edit_spans(existing, old_text);
    // Model read_file çıktısındaki "12: " satır numaralarını da kopyaladıysa onları atıp yeniden dene.
    let unnumbered = if match_spans.is_empty() { strip_line_numbers(old_text) } else { None };
    let unnumbered_new;
    let (old_text, new_text) = match &unnumbered {
        Some(clean) => {
            (match_spans, match_mode) = find_edit_spans(existing, clean);
            unnumbered_new = strip_numbers_near(new_text, old_text);
            (clean.as_str(), unnumbered_new.as_str())
        }
        None => (old_text, new_text),
    };
    (match_spans, match_mode, old_text.to_string(), new_text.to_string())
}

fn apply_replacements(
    existing: &str,
    affected_spans: &[(usize, usize)],
    match_mode: EditMatchMode,
    old_text: &str,
    effective_new_text: &str,
) -> (String, Vec<String>) {
    let mut updated = String::with_capacity(existing.len() + effective_new_text.len());
    let mut cursor = 0usize;
    let mut replacements: Vec<String> = Vec::new();
    for &(s, e) in affected_spans {
        if s >= cursor && e <= existing.len() && s <= e {
            updated.push_str(&existing[cursor..s]);
            let replacement = if match_mode == EditMatchMode::LineTrimmed { fit_indentation(&existing[s..e], old_text, effective_new_text) } else { effective_new_text.to_string() };
            updated.push_str(&replacement);
            if replacements.len() < 3 {
                replacements.push(replacement);
            }
            cursor = e;
        }
    }
    updated.push_str(&existing[cursor..]);
    (updated, replacements)
}

/// Değişikliğin satır satır farkı.
fn diff_block(existing: &str, affected_spans: &[(usize, usize)], replacements: &[String], match_lines: &[usize]) -> String {
    // Aynı değişiklik birçok yerde yapıldıysa ilk birkaçı gösterilir; hepsinin satırı başlıkta yazar.
    const SHOWN_EDITS: usize = 3;
    let mut hunks: Vec<String> = Vec::new();
    let mut shift = 0isize;
    for ((&(start, end), replacement), &line) in affected_spans.iter().zip(replacements).zip(match_lines) {
        let from = existing[..start].rfind('\n').map_or(0, |i| i + 1);
        let to = if existing[..end].ends_with('\n') { end } else { existing[end..].find('\n').map_or(existing.len(), |i| end + i) };
        let after = format!("{}{replacement}{}", &existing[from..start], &existing[end..to]);
        let new_line = line.saturating_add_signed(shift);
        hunks.extend(minus_tools::line_diff::hunks(&existing[from..to], &after, (line, new_line)));
        shift += replacement.matches('\n').count() as isize - existing[start..end].matches('\n').count() as isize;
    }
    if affected_spans.len() > SHOWN_EDITS {
        hunks.push(format!("… (+{} yerde aynı değişiklik)", affected_spans.len() - SHOWN_EDITS));
    }
    format!(
        "\n```diff\n{}\n```",
        hunks.join("\n")
    )
}

fn line_label(match_lines: &[usize], new_line_cnt: usize) -> String {
    if match_lines.len() == 1 {
        let s = match_lines[0];
        let e = s + new_line_cnt.saturating_sub(1);
        if s == e {
            format!("Satır {s}")
        } else {
            format!("Satır {s}–{e}")
        }
    } else {
        let preview: Vec<String> = match_lines.iter().take(10).map(|n| n.to_string()).collect();
        if match_lines.len() > 10 {
            format!("Satır {}, … (+{})", preview.join(", "), match_lines.len() - 10)
        } else {
            format!("Satır {}", preview.join(", "))
        }
    }
}

pub(super) fn write_file_tool(state: &AppState, sid: Option<&str>, args: &Value) -> Option<String> {
    Some({
        let p_str = args.get("path").and_then(|v| v.as_str()).unwrap_or("").trim();
        if p_str.is_empty() {
            return Some("Hata: path boş".to_string());
        }
        // Eksik alan boş metin sayılmaz; dosyayı sıfırlardı.
        let Some(content) = args.get("content").and_then(|v| v.as_str()) else {
            return Some("Hata: content verilmedi, dosyaya dokunulmadı. Boş dosya için content: \"\" yaz.".to_string());
        };
        let abs = match resolve_and_confine_fs_path(state, sid, p_str, true) {
            Ok(p) => p,
            Err(e) => return Some(e),
        };
        if let Ok(sym_meta) = fs::symlink_metadata(&abs)
            && sym_meta.file_type().is_symlink()
        {
            return Some("Güvenlik engeli: Sembolik bağ (symlink) üzerine yazılamaz.".to_string());
        }
        if let Some(parent) = abs.parent()
            && let Err(e) = fs::create_dir_all(parent)
        {
            return Some(format!("Klasör oluşturulamadı ({}): {e}", shown(parent)));
        }
        match write_with_history(state, sid, &abs, &encode_like_existing(&abs, content)) {
            Ok(()) => {
                let syntax_note = hooks::validate_file_syntax(p_str, content)
                    .map(|w| format!("\n[UYARI] {w}"))
                    .unwrap_or_default();
                format!("Yazıldı: {} ({} bayt){syntax_note}", shown(&abs), content.len())
            }
            Err(e) => format!("Yazma hatası ({}): {e}", shown(&abs)),
        }
    })
}

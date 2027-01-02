//! `read_file` aracı.

use super::*;

pub(super) fn read_file_tool(state: &AppState, sid: Option<&str>, args: &Value) -> Option<String> {
    Some({
        let p_str = args.get("path").and_then(|v| v.as_str()).unwrap_or("").trim();
        if p_str.is_empty() {
            return Some("Hata: path boş".to_string());
        }
        let raw_candidate = resolve_fs_tool_path(state, sid, p_str, false);
        if let Ok(sym_meta) = fs::symlink_metadata(&raw_candidate)
            && sym_meta.file_type().is_symlink()
        {
            return Some("Güvenlik engeli: Sembolik bağ (symlink) okunamaz.".to_string());
        }
        let abs = match resolve_and_confine_fs_path(state, sid, p_str, false) {
            Ok(p) => p,
            Err(e) => return Some(e),
        };
        if let Ok(sym_meta) = fs::symlink_metadata(&abs)
            && sym_meta.file_type().is_symlink()
        {
            return Some("Güvenlik engeli: Sembolik bağ (symlink) okunamaz.".to_string());
        }
        let ext_lower = abs
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        if matches!(ext_lower.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp") {
            return Some(match fs::metadata(&abs) {
                Ok(meta) => {
                    let ps = shown(&abs).to_string();
                    format!(
                        "{IMAGE_OPENED}{} bayt): {ps}\n\n![Görsel]({ps})",
                        meta.len()
                    )
                }
                Err(e) => format!("Okuma hatası (görsel, {}): {e}", shown(&abs)),
            });
        }
        if is_document(&abs) {
            let start_opt = args.get("start_line").and_then(|v| v.as_u64()).map(|n| n as usize);
            let end_opt = args.get("end_line").and_then(|v| v.as_u64()).map(|n| n as usize);
            return Some(read_pdf_text_with_slice(&abs, start_opt, end_opt));
        }
        const MAX_FS_READ_BYTES: u64 = 16 * 1024 * 1024;
        let start_opt = args.get("start_line").and_then(|v| v.as_u64()).map(|n| n as usize);
        let end_opt = args.get("end_line").and_then(|v| v.as_u64()).map(|n| n as usize);
        const MAX_READ_CHARS: usize = 64_000;
        if fs::metadata(&abs).is_ok_and(|meta| meta.len() > MAX_FS_READ_BYTES) {
            return Some(read_lines_of_big_file(&abs, start_opt.unwrap_or(1).max(1), end_opt, MAX_READ_CHARS));
        }
        let txt = match fs::read(&abs) {
            Ok(bytes) => match decode_text_bytes(&bytes) {
                Some(s) => s,
                None => return Some(format!("Hata: İkili (binary) dosya metin olarak okunamaz: {}", shown(&abs))),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Some(format!("Hata: Dosya yok: {}{}", shown(&abs), similar_paths(&abs, &session_workspace(state, sid))));
            }
            Err(e) => return Some(format!("Okuma hatası ({}): {e}", shown(&abs))),
        };
        slice_or_head(txt, start_opt, end_opt, MAX_READ_CHARS)
    })
}

/// İstenen satır aralığı; aralık yoksa dosyanın sınıra sığan başı.
fn slice_or_head(txt: String, start_opt: Option<usize>, end_opt: Option<usize>, max_chars: usize) -> String {
    if start_opt.is_some() || end_opt.is_some() {
        let req_s = start_opt.unwrap_or(1).max(1);
        let req_e = end_opt.unwrap_or(usize::MAX).max(req_s);
        let all_lines: Vec<&str> = txt.lines().collect();
        let total_lines = all_lines.len();
        let total_chars = txt.chars().count();
        if total_lines == 0 {
            return "[Satır 0..0 / Toplam 0]\n(boş dosya)".to_string();
        }
        if req_s > total_lines {
            return format!(
                "[Satır {req_s}..{req_s} / Toplam {total_lines}]\n(istenen başlangıç satırı dosya sonunu aşıyor)"
        );
        }
        let actual_e = req_e.min(total_lines);
        let header = format!("[Satır {req_s}..{actual_e} / Toplam {total_lines}]\n");
        let mut out = header;
        let mut out_chars = out.chars().count();
        let mut shown_lines: usize = 0;
        let mut truncated = false;
        for (offset, text) in all_lines[req_s - 1..actual_e].iter().enumerate() {
            let ln = req_s + offset;
            let formatted = format!("{ln}: {text}\n");
            let fc = formatted.chars().count();
            if out_chars + fc > max_chars {
                if shown_lines == 0 {
                    let avail = max_chars.saturating_sub(out_chars);
                    out.push_str(&truncate_utf8_chars(&formatted, avail));
                    shown_lines = 1;
                }
                truncated = true;
                break;
            }
            out.push_str(&formatted);
            out_chars += fc;
            shown_lines += 1;
        }
        if truncated {
            let last_shown = req_s + shown_lines.saturating_sub(1);
            let next_s = (last_shown + 1).min(total_lines);
            let next_e = (next_s + 399).min(total_lines);
            format!(
                "{out}\n[KESİLDİ: 64.000 karakter sınırına ulaşıldı (satır {req_s}..{last_shown} gösterildi, toplam {total_lines} satır / {total_chars} karakter). Devamını okumak için read_file aracını start_line={next_s} ve end_line={next_e} ile çağır.]"
            )
        } else {
            out
        }
    } else {
        let total_lines = txt.lines().count();
        let total_chars = txt.chars().count();
        if total_chars > max_chars {
            let raw_head = truncate_utf8_chars(&txt, max_chars);
            let (head, shown_lines) = match raw_head.rfind('\n') {
                Some(nl) => {
                    let clean_head = &raw_head[..nl];
                    let cnt = clean_head.split('\n').count();
                    (clean_head, cnt)
                }
                None => (raw_head.as_str(), 1),
            };
            let next_s = (shown_lines + 1).min(total_lines.max(1));
            let next_e = (next_s + 399).min(total_lines.max(next_s));
            format!(
                "{head}\n\n[KESİLDİ: Dosya büyük olduğu için ilk {shown_lines} tam satır (≤ 64.000 karakter) gösterildi. Toplam {total_lines} satır / {total_chars} karakter var. Kalanını okumak için read_file aracını start_line={next_s} ve end_line={next_e} parametreleriyle kullan.]"
            )
        } else {
            txt
        }
    }
}

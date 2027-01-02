//! Düzenlenecek metni dosyada bulur, bulamazsa nedenini söyler.

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EditMatchMode {
    Exact,
    NormalizedEol,
    LineTrimmed,
}

/// Girintisi dosyadakinden farklı yazılmış düzenlemeyi dosyanın girintisine uydurur: değişmeyen satırlar dosyadaki
/// hâliyle kalır, yeniler ilk satırdaki fark kadar kaydırılır.
pub(super) fn fit_indentation(matched: &str, old_text: &str, new_text: &str) -> String {
    let indent = |line: &str| line[..line.len() - line.trim_start().len()].to_string();
    let pairs: Vec<(&str, &str)> = old_text.lines().zip(matched.lines()).filter(|(old, _)| !old.trim().is_empty()).collect();
    let Some((old_indent, file_indent)) = pairs.first().map(|(old, file)| (indent(old), indent(file))) else {
        return new_text.to_string();
    };
    let fit = |line: &str| {
        let text = line.trim_end_matches(['\r', '\n']);
        let eol = &line[text.len()..];
        if text.trim().is_empty() {
            return line.to_string();
        }
        if let Some((_, kept)) = pairs.iter().find(|(old, _)| old.trim_end() == text.trim_end()) {
            return format!("{kept}{eol}");
        }
        let own = indent(text);
        let fitted = match own.strip_prefix(&old_indent) {
            Some(deeper) => format!("{file_indent}{deeper}"),
            None => file_indent.chars().take(file_indent.chars().count().saturating_sub(old_indent.len() - own.len())).collect(),
        };
        format!("{fitted}{}{eol}", text.trim_start())
    };
    new_text.split_inclusive('\n').map(fit).collect()
}

/// Dolu satırların tümü `12: ` biçiminde numaralıysa numaraları atar.
pub(super) fn strip_line_numbers(text: &str) -> Option<String> {
    let mut out = Vec::new();
    let mut any = false;
    for line in text.split('\n') {
        if line.trim().is_empty() {
            out.push(line);
            continue;
        }
        let (no, rest) = line.split_once(':')?;
        if no.is_empty() || !no.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        any = true;
        out.push(rest.strip_prefix(' ').unwrap_or(rest));
    }
    any.then(|| out.join("\n"))
}

/// `new_text` içinden satır numaralarını atar. Yalnızca bir kısmı numaralıysa, `old_text`in numaralarını sürdürenler
/// atılır; öteki satırlar olduğu gibi kalır.
pub(super) fn strip_numbers_near(new_text: &str, old_text: &str) -> String {
    if let Some(clean) = strip_line_numbers(new_text) {
        return clean;
    }
    let number = |line: &str| line.split_once(':').and_then(|(no, rest)| Some((no.parse::<usize>().ok()?, rest.strip_prefix(' ').unwrap_or(rest).to_string())));
    let first = old_text.lines().find_map(number).map_or(0, |(no, _)| no);
    let range = first..first + old_text.lines().count() + new_text.lines().count();
    let clean = |line: &str| number(line).filter(|(no, _)| range.contains(no)).map_or_else(|| line.to_string(), |(_, rest)| rest);
    new_text.split('\n').map(clean).collect::<Vec<_>>().join("\n")
}

struct LineSpan<'a> {
    start: usize,
    end_no_eol: usize,
    end_with_eol: usize,
    text: &'a str,
}

pub(super) fn find_edit_spans(existing: &str, old_text: &str) -> (Vec<(usize, usize)>, EditMatchMode) {
    // 1. Birebir bayt eşleşmesi
    let exact: Vec<(usize, usize)> = existing
        .match_indices(old_text)
        .map(|(s, m)| (s, s + m.len()))
        .collect();
    if !exact.is_empty() {
        return (exact, EditMatchMode::Exact);
    }

    // 2. CRLF <-> LF normalize eşleşmesi (orijinal bayt ofset haritasıyla)
    let norm_old = old_text.replace("\r\n", "\n");
    let eol_matches = normalized_eol_spans(existing, &norm_old);
    if !eol_matches.is_empty() {
        return (eol_matches, EditMatchMode::NormalizedEol);
    }

    // 3. Satır bazlı kırpılmış (girinti / satır sonu boşluğu toleranslı) eşleşme
    let trailing_nl = norm_old.ends_with('\n');
    let mut old_lines: Vec<&str> = norm_old.split('\n').collect();
    if trailing_nl {
        old_lines.pop();
    }
    if old_lines.is_empty() || !old_lines.iter().any(|l| !l.trim().is_empty()) {
        return (Vec::new(), EditMatchMode::Exact);
    }

    let ex_lines = line_spans(existing);

    let win = old_lines.len();
    if ex_lines.len() >= win {
        let mut trimmed_spans: Vec<(usize, usize)> = Vec::new();
        let mut i = 0usize;
        while i + win <= ex_lines.len() {
            let all_match = (0..win).all(|k| ex_lines[i + k].text.trim() == old_lines[k].trim());
            if all_match {
                let s = ex_lines[i].start;
                let e = if trailing_nl {
                    ex_lines[i + win - 1].end_with_eol
                } else {
                    ex_lines[i + win - 1].end_no_eol
                };
                trimmed_spans.push((s, e));
                i += win;
            } else {
                i += 1;
            }
        }
        if !trimmed_spans.is_empty() {
            return (trimmed_spans, EditMatchMode::LineTrimmed);
        }
    }

    (Vec::new(), EditMatchMode::Exact)
}

/// CRLF/LF farkı yok sayılarak aranır; konumlar asıl dosyaya göredir.
fn normalized_eol_spans(existing: &str, norm_old: &str) -> Vec<(usize, usize)> {
    let mut norm_existing = String::with_capacity(existing.len());
    let mut norm_to_orig: Vec<usize> = Vec::with_capacity(existing.len() + 1);
    let bytes = existing.as_bytes();
    let mut idx = 0usize;
    while idx < bytes.len() {
        if bytes[idx] == b'\r' && idx + 1 < bytes.len() && bytes[idx + 1] == b'\n' {
            norm_existing.push('\n');
            norm_to_orig.push(idx);
            idx += 2;
        } else {
            let Some(ch) = existing[idx..].chars().next() else { break };
            let clen = ch.len_utf8();
            norm_existing.push(ch);
            for b in 0..clen {
                norm_to_orig.push(idx + b);
            }
            idx += clen;
        }
    }
    norm_to_orig.push(existing.len());

    norm_existing
        .match_indices(norm_old)
        .map(|(ns, m)| (norm_to_orig[ns], norm_to_orig[ns + m.len()]))
        .collect()
}

/// Dosyanın satırları, bayt konumlarıyla.
fn line_spans(existing: &str) -> Vec<LineSpan<'_>> {
    let mut ex_lines: Vec<LineSpan<'_>> = Vec::new();
    let mut pos = 0usize;
    while pos < existing.len() {
        let rest = &existing[pos..];
        if let Some(nl_rel) = rest.find('\n') {
            let end_with_eol = pos + nl_rel + 1;
            let end_no_eol = if nl_rel > 0 && rest.as_bytes()[nl_rel - 1] == b'\r' {
                pos + nl_rel - 1
            } else {
                pos + nl_rel
            };
            ex_lines.push(LineSpan {
                start: pos,
                end_no_eol,
                end_with_eol,
                text: &existing[pos..end_no_eol],
            });
            pos = end_with_eol;
        } else {
            let end = existing.len();
            let end_no_eol = if rest.ends_with('\r') { end - 1 } else { end };
            ex_lines.push(LineSpan {
                start: pos,
                end_no_eol,
                end_with_eol: end,
                text: &existing[pos..end_no_eol],
            });
            break;
        }
    }
    ex_lines
}

pub(super) fn build_edit_not_found_diagnostic(existing: &str, old_text: &str, abs: &Path) -> String {
    let mut msg = format!("Hata: old_text dosyada bulunamadı ({}).", shown(abs));

    // read_file satır numarası öneki (ör. "123: kod" veya "123 | kod") yapıştırılmış mı?
    let has_line_prefix = old_text.lines().any(|l| {
        let t = l.trim_start();
        let digits = t.bytes().take_while(|b| b.is_ascii_digit()).count();
        if digits == 0 {
            return false;
        }
        let after = &t[digits..];
        after.starts_with(": ") || after.starts_with(" | ") || after.starts_with('|')
    });
    if has_line_prefix {
        msg.push_str(
            "\n[İPUCU] old_text içine satır numarası (ör. '123:') ekleme; yalnızca ham dosya metnini yaz.",
        );
    }

    // En ayırt edici eşleşen satırı bulup dosyadaki gerçek satırları göster
    let mut candidates: Vec<&str> = old_text
        .lines()
        .map(str::trim)
        .filter(|l| l.len() >= 4)
        .collect();
    candidates.sort_by_key(|c| std::cmp::Reverse(c.len()));
    let all_lines: Vec<&str> = existing.lines().collect();
    let hit_idx = candidates.iter().find_map(|needle| {
        let needle_low = needle.to_ascii_lowercase();
        all_lines
            .iter()
            .position(|l| l.to_ascii_lowercase().contains(&needle_low))
    });
    if let Some(hit_idx) = hit_idx {
        let from = hit_idx.saturating_sub(2);
        let to = (hit_idx + 3).min(all_lines.len());
        msg.push_str("\n[YAKIN EŞLEŞME — dosyadaki güncel satırlar]:");
        for (i, line) in all_lines[from..to].iter().enumerate() {
            msg.push_str(&format!("\n{}: {}", from + i + 1, line));
        }
    }
    msg.push_str("\nÖnce read_file ile güncel satırları okuyup old_text'i birebir eşleştir.");
    msg
}

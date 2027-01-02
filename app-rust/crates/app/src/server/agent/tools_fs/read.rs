//! Dosya okuma: satır aralığı, büyük dosya, benzer yol önerisi.

use super::*;
use minus_core::text::edit_distance;

/// Satırın en çok `limit` baytını `line` içine alır, kalanını okuyup atar. Atılan bayt sayısını, dosya bittiyse `None` döner.
pub(super) fn read_line_start(reader: &mut impl std::io::BufRead, limit: usize, line: &mut Vec<u8>) -> Option<u64> {
    line.clear();
    let mut skipped = 0;
    while let Ok(buffer) = reader.fill_buf() && !buffer.is_empty() {
        let end = buffer.iter().position(|b| *b == b'\n');
        let used = end.map_or(buffer.len(), |i| i + 1);
        let kept = used.min(limit - line.len());
        line.extend_from_slice(&buffer[..kept]);
        skipped += (used - kept) as u64;
        reader.consume(used);
        if end.is_some() {
            break;
        }
    }
    (!line.is_empty()).then_some(skipped)
}

/// Belleğe alınmayacak kadar büyük dosyanın istenen satırlarını akışla okur.
pub(super) fn read_lines_of_big_file(path: &Path, start: usize, end: Option<usize>, max_chars: usize) -> String {
    use std::io::BufRead;
    let file = match fs::File::open(path) {
        Ok(f) => f,
        Err(e) => return format!("Okuma hatası ({}): {e}", shown(path)),
    };
    let size = file.metadata().map_or(0, |m| m.len());
    let mut reader = std::io::BufReader::with_capacity(1 << 20, file);
    if reader.fill_buf().is_ok_and(|head| head[..head.len().min(8_192)].contains(&0)) {
        return format!("Hata: İkili (binary) ya da UTF-16 dosya bu boyutta ({} MB) metin olarak okunamaz: {}", size >> 20, shown(path));
    }
    let end = end.unwrap_or(usize::MAX).max(start);
    let (mut out, mut chars, mut shown_to, mut total) = (String::new(), 0usize, 0usize, 0usize);
    let (mut line, mut full) = (Vec::new(), false);
    // Son satır satır sonu olmadan bitebilir.
    let mut open_line = false;
    loop {
        // Gösterilmeyecek satırlar yalnız sayılır.
        if total + 1 < start || full || total >= end {
            let Ok(buffer) = reader.fill_buf() else { break };
            if buffer.is_empty() {
                break;
            }
            let wanted = if full || total >= end { usize::MAX } else { start - 1 - total };
            let mut used = buffer.len();
            let mut seen = 0;
            for (i, _) in buffer.iter().enumerate().filter(|(_, b)| **b == b'\n') {
                seen += 1;
                if seen == wanted {
                    used = i + 1;
                    break;
                }
            }
            total += seen;
            open_line = buffer[used - 1] != b'\n';
            reader.consume(used);
            continue;
        }
        open_line = false;
        // Gösterilemeyecek kadarı belleğe alınmaz.
        let Some(skipped) = read_line_start(&mut reader, max_chars * 4, &mut line) else { break };
        total += 1;
        let kept = line.len() as u64;
        if skipped > 0 && let Err(e) = std::str::from_utf8(&line) && e.error_len().is_none() {
            // Yarıda kalan harf, satırın başka bir kodlamada sanılmasına yol açardı.
            line.truncate(e.valid_up_to());
        }
        let text = decode_text_bytes(&line).unwrap_or_else(|| String::from_utf8_lossy(&line).replace('\0', "\u{FFFD}"));
        let text = text.trim_end_matches(['\r', '\n']);
        if skipped > 0 {
            let room = max_chars.saturating_sub(200);
            let start: String = text.chars().take(room).collect();
            let row = format!("{total}: {start}\n[KESİLDİ: {total}. satır {} KB, yalnız başı gösterildi. Aradığın bir şey varsa search_files kullan.]\n", (kept + skipped) >> 10);
            if shown_to == 0 {
                out.push_str(&row);
                shown_to = total;
            }
            full = true;
            continue;
        }
        let row = format!("{total}: {text}\n");
        let length = row.chars().count();
        if chars + length > max_chars {
            full = true;
            if shown_to > 0 {
                continue;
            }
            out.push_str(&truncate_utf8_chars(&row, max_chars));
        } else {
            out.push_str(&row);
        }
        chars += length;
        shown_to = total;
    }
    total += usize::from(open_line);
    if shown_to == 0 {
        return format!("[Satır {start}..{start} / Toplam {total}]\n(istenen başlangıç satırı dosya sonunu aşıyor)");
    }
    let more = if shown_to < total.min(end) { format!("\n[KESİLDİ: devamı için start_line={} ver. Aradığın bir şey varsa önce search_files kullan.]", shown_to + 1) } else { String::new() };
    format!("[Satır {start}..{shown_to} / Toplam {total}]\n{out}{more}")
}

/// Bulunamayan dosya için öneri: aynı klasörde adı benzeyenler, yoksa çalışma klasöründe aynı adlılar.
pub(super) fn similar_paths(missing: &Path, workspace: &Path) -> String {
    let name = missing.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    let mut close: Vec<(usize, String)> = Vec::new();
    if let Some(entries) = missing.parent().and_then(|p| fs::read_dir(p).ok()) {
        for entry in entries.flatten().take(2_000) {
            let found = entry.file_name().to_string_lossy().to_string();
            let low = found.to_lowercase();
            let stem = |s: &str| s.rsplit_once('.').map_or(s.to_string(), |(a, _)| a.to_string());
            let distance = if stem(&low) == stem(&name) { 1 } else { edit_distance(&low, &name) };
            if distance <= (name.chars().count() / 4).clamp(1, 4) && !is_protected_windows_path(&entry.path()) {
                close.push((distance, shown(&entry.path())));
            }
        }
    }
    close.sort();
    let mut found: Vec<String> = close.into_iter().take(3).map(|(_, p)| p).collect();
    if found.is_empty() && !name.is_empty() && workspace.is_dir() {
        // Ad glob sayılmasın; köşeli parantezli adlar az, onlarda öneri verilmez.
        let exact = (!name.contains(['*', '?', '[', '{'])).then(|| minus_tools::search::find_files(workspace, Path::new(""), &format!("**/{name}"), 3, protected_path_filter()).ok()).flatten();
        found = exact.unwrap_or_default().lines().filter_map(|l| l.split_once('\t')).map(|(p, _)| p.to_string()).collect();
    }
    if !found.is_empty() {
        return format!(". Bunu mu aradın: {}", found.join(", "));
    }
    // Yakın ad yok: var olan en yakın klasörde ne olduğu söylenir ki model bir sonraki adı da tahmin etmesin.
    const SHOWN: usize = 30;
    let listing = missing.ancestors().skip(1).find(|p| p.is_dir()).filter(|p| p.parent().is_some()).and_then(|dir| {
        let mut names: Vec<String> = fs::read_dir(dir).ok()?.flatten().take(2_000).filter(|e| !is_protected_windows_path(&e.path())).map(|e| e.file_name().to_string_lossy().to_string() + if e.path().is_dir() { "/" } else { "" }).collect();
        names.sort();
        let more = names.len().saturating_sub(SHOWN);
        names.truncate(SHOWN);
        (!names.is_empty()).then(|| format!(". {} içinde olanlar: {}{}", shown(dir), names.join(", "), if more > 0 { format!(" ve {more} tane daha") } else { String::new() }))
    });
    listing.unwrap_or_default() + ". Adı tahmin etme, find_files ile ara."
}

pub(super) fn decode_text_bytes(bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() {
        return Some(String::new());
    }
    // 1. UTF-16 LE BOM (PowerShell 5.1 '>' / Out-File varsayılanı)
    if bytes.starts_with(&[0xFF, 0xFE]) && bytes.len() >= 2 {
        let rest = &bytes[2..];
        let units: Vec<u16> = rest
            .as_chunks::<2>().0.iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return Some(String::from_utf16_lossy(&units));
    }
    // 2. UTF-16 BE BOM
    if bytes.starts_with(&[0xFE, 0xFF]) && bytes.len() >= 2 {
        let rest = &bytes[2..];
        let units: Vec<u16> = rest
            .as_chunks::<2>().0.iter()
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        return Some(String::from_utf16_lossy(&units));
    }
    // 3. UTF-8 (isteğe bağlı UTF-8 BOM temizlenir)
    if let Ok(s) = std::str::from_utf8(bytes) {
        if s.contains('\0') {
            return None;
        }
        return Some(s.strip_prefix('\u{FEFF}').unwrap_or(s).to_string());
    }
    // 4. BOM'suz UTF-16 LE sezgisi (çift uzunluk, tek indekslerde yoğun 0x00, çift indekslerde neredeyse hiç 0x00 yok)
    if bytes.len() >= 8 && bytes.len().is_multiple_of(2) {
        let sample_pairs = (bytes.len() / 2).min(256);
        let mut odd_nul = 0usize;
        let mut even_nul = 0usize;
        for i in 0..sample_pairs {
            if bytes[2 * i] == 0 {
                even_nul += 1;
            }
            if bytes[2 * i + 1] == 0 {
                odd_nul += 1;
            }
        }
        if odd_nul * 10 >= sample_pairs * 4 && even_nul * 20 <= sample_pairs {
            let units: Vec<u16> = bytes
                .as_chunks::<2>().0.iter()
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            return Some(String::from_utf16_lossy(&units));
        }
    }
    // 5. NUL baytı içermiyorsa Windows-1254 / Latin-1 metin -> Türkçe ANSI kod sayfasıyla oku
    if !bytes.contains(&0) {
        return Some(encoding_rs::WINDOWS_1254.decode_without_bom_handling(bytes).0.into_owned());
    }
    None
}

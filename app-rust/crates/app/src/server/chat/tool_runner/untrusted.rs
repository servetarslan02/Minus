//! Dışarıdan gelen metindeki sahte sınır etiketlerini temizler.


/// Harici çıktı içindeki `<untrusted_external_data>` / `</untrusted_external_data>` etiketlerini
/// büyük/küçük harf ve boşluk varyasyonlarına karşı etkisizleştirir (XML sınır kaçışı koruması).
pub(in super::super) fn sanitize_untrusted_boundary_tags(text: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let needle = "untrusted_external_data";
    if !lower.contains(needle) {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut last = 0usize;
    let bytes = text.as_bytes();
    let mut search = 0usize;
    while let Some(rel) = lower[search..].find(needle) {
        let pos = search + rel;
        let tag_start = text[last..pos].rfind('<').map(|p| last + p);
        if let Some(ts) = tag_start {
            let between = &text[ts + 1..pos];
            if between.chars().all(|c| c == '/' || c.is_ascii_whitespace()) {
                out.push_str(&text[last..ts]);
                out.push('[');
                let after_needle = pos + needle.len();
                if let Some(close_rel) = bytes[after_needle..].iter().position(|&b| b == b'>') {
                    let close_pos = after_needle + close_rel;
                    out.push_str(&text[ts + 1..close_pos]);
                    out.push(']');
                    last = close_pos + 1;
                    search = last;
                    continue;
                }
                last = ts + 1;
            }
        }
        search = pos + needle.len();
    }
    out.push_str(&text[last..]);
    out
}

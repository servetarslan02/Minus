//! Yanıt akarken seslendirilecek cümleleri ayırır. Ses tanıma ve seslendirme bulutta yapılır (`minus-rag`).

pub const MAX_UNPUNCTUATED_CHARS: usize = 400;
const MAX_BUFFER_BYTES: usize = 64 * 1024;

/// Akışlı canlı seslendirme (Streaming Read-Aloud): LLM yanıt üretirken tamamlanan
/// her cümleyi gecikmesiz olarak TTS kuyruğuna çıkarır.
#[derive(Default, Debug)]
pub struct SentenceStreamBuffer {
    buf: String,
    cursor: usize,
}

impl SentenceStreamBuffer {
    fn active(&self) -> &str {
        &self.buf[self.cursor..]
    }

    fn compact_if_needed(&mut self) {
        if self.cursor >= self.buf.len() {
            self.buf.clear();
            self.cursor = 0;
        } else if self.cursor >= 4096 {
            self.buf.drain(..self.cursor);
            self.cursor = 0;
        }
    }

    pub fn push(&mut self, delta: &str) -> Vec<String> {
        let mut ready = Vec::new();
        if self.active().len().saturating_add(delta.len()) > MAX_BUFFER_BYTES {
            if let Some(flushed) = self.flush() {
                ready.push(flushed);
            }
            if delta.len() > MAX_BUFFER_BYTES {
                let mut cut = MAX_BUFFER_BYTES;
                while cut > 0 && !delta.is_char_boundary(cut) {
                    cut -= 1;
                }
                self.buf.push_str(&delta[..cut]);
            } else {
                self.buf.push_str(delta);
            }
        } else {
            self.buf.push_str(delta);
        }
        loop {
            let split_at = self.find_sentence_boundary();
            match split_at {
                Some(idx) => {
                    let s = self.active()[..idx].trim().to_string();
                    self.cursor += idx;
                    if !s.is_empty() {
                        ready.push(s);
                    }
                }
                None => break,
            }
        }
        self.compact_if_needed();
        ready
    }

    pub fn flush(&mut self) -> Option<String> {
        let rem = self.active().trim().to_string();
        self.buf.clear();
        self.cursor = 0;
        if rem.is_empty() {
            None
        } else {
            Some(rem)
        }
    }

    fn is_common_abbreviation(prefix: &str) -> bool {
        let last_word = prefix
            .split(|c: char| c.is_whitespace() || matches!(c, '(' | '[' | '"' | '\''))
            .next_back()
            .unwrap_or("")
            .trim_end_matches('.')
            .to_lowercase()
            .chars()
            .filter(|&c| c != '\u{0307}')
            .collect::<String>();
        matches!(
            last_word.as_str(),
            "dr" | "prof" | "doç" | "doc" | "av" | "vb" | "vs" | "ör" | "or"
                | "bkz" | "mr" | "mrs" | "ms" | "st" | "no" | "sn"
                | "yrd" | "cad" | "mah" | "yy"
        )
    }

    fn find_sentence_boundary(&self) -> Option<usize> {
        let slice = self.active();
        let bytes = slice.as_bytes();
        let mut char_count = 0usize;
        let mut last_ws_end: Option<usize> = None;
        let mut max_char_byte_end: Option<usize> = None;
        let mut prev_char: Option<char> = None;
        for (i, ch) in slice.char_indices() {
            char_count += 1;
            let end = i + ch.len_utf8();
            if ch.is_whitespace() && char_count <= MAX_UNPUNCTUATED_CHARS {
                last_ws_end = Some(end);
            }
            if char_count == MAX_UNPUNCTUATED_CHARS {
                max_char_byte_end = Some(end);
            }
            if matches!(ch, '.' | '!' | '?' | '\n') {
                // Kapanış tırnak/parantez karakterlerini cümleye dahil et
                let mut split_end = end;
                while let Some(next_ch) = slice[split_end..].chars().next() {
                    if matches!(next_ch, '"' | '\'' | '”' | '’' | ')' | ']') {
                        split_end += next_ch.len_utf8();
                    } else {
                        break;
                    }
                }
                let followed_by_space = if ch == '\n' {
                    true
                } else {
                    slice[split_end..]
                        .chars()
                        .next()
                        .is_some_and(|c| c.is_whitespace())
                };
                if !followed_by_space {
                    prev_char = Some(ch);
                    continue;
                }
                if ch == '.' {
                    // Üç nokta ("..." veya "…") ve Türkçe sıra sayıları ("1. sırada") ve kısaltmalarda bölme yapma
                    if (i > 0 && bytes[i - 1] == b'.')
                        || prev_char.is_some_and(|p| p == '\u{2026}' || p.is_ascii_digit())
                    {
                        prev_char = Some(ch);
                        continue;
                    }
                    if char_count < 6 || Self::is_common_abbreviation(&slice[..i]) {
                        prev_char = Some(ch);
                        continue;
                    }
                    return Some(split_end);
                }
                if char_count >= 3 {
                    return Some(split_end);
                }
            }
            prev_char = Some(ch);
        }
        if char_count >= MAX_UNPUNCTUATED_CHARS {
            return last_ws_end.or(max_char_byte_end);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sentence_stream_buffer_yields_sentences_incrementally() {
        let mut b = SentenceStreamBuffer::default();
        assert!(b.push("Merhaba dünya").is_empty());
        let s1 = b.push(". İkinci cümle! ");
        assert_eq!(s1, vec!["Merhaba dünya.", "İkinci cümle!"]);
        assert_eq!(b.flush(), None);
    }

    #[test]
    fn sentence_stream_buffer_does_not_split_decimals_and_handles_short_exclamations() {
        let mut b = SentenceStreamBuffer::default();
        assert!(b.push("Toplam tutar 3.").is_empty());
        assert!(b.push("14 TL").is_empty());
        let out = b.push(". Evet! Tamam?\nSon satır");
        assert_eq!(out, vec!["Toplam tutar 3.14 TL.", "Evet!", "Tamam?"]);
        assert_eq!(b.flush().as_deref(), Some("Son satır"));
    }

    #[test]
    fn sentence_stream_buffer_keeps_abbreviations_and_ellipsis_intact() {
        let mut b = SentenceStreamBuffer::default();
        let out = b.push("Dr. Ahmet geldi. Elma, armut vb. meyveler... Neyse bitti. ");
        assert_eq!(
            out,
            vec![
                "Dr. Ahmet geldi.",
                "Elma, armut vb. meyveler... Neyse bitti."
            ]
        );
        assert_eq!(b.flush(), None);
    }

    #[test]
    fn sentence_stream_buffer_bounds_long_unpunctuated_text() {
        let mut b = SentenceStreamBuffer::default();
        let long_text = "kelime ".repeat(90); // 630 karakter, noktalama yok
        let chunks = b.push(&long_text);
        assert!(!chunks.is_empty(), "Uzun noktalıksız metin parçalanmalı");
        assert!(chunks.iter().all(|c| c.chars().count() <= MAX_UNPUNCTUATED_CHARS));
        let rem = b.flush();
        assert!(rem.is_some());
    }

    #[test]
    fn sentence_stream_buffer_handles_turkish_ordinals_abbrevs_nbsp_quotes_and_cap() {
        let mut b = SentenceStreamBuffer::default();
        let out = b.push("Yrd. Doç. Ali, Cad. ve Mah. ile 20. yy. tarihinde 1. sırada! \"Merhaba\u{00A0}dünya!\" dedi. ");
        assert_eq!(
            out,
            vec![
                "Yrd. Doç. Ali, Cad. ve Mah. ile 20. yy. tarihinde 1. sırada!",
                "\"Merhaba\u{00A0}dünya!\"",
                "dedi."
            ]
        );
        assert_eq!(b.flush(), None);

        // Yıkıcı: MAX_BUFFER_BYTES aşımında bellek sınırsız büyümemeli
        let huge = "a".repeat(MAX_BUFFER_BYTES + 1024);
        let chunks = b.push(&huge);
        assert!(!chunks.is_empty());
        assert!(b.active().len() <= MAX_BUFFER_BYTES);
    }
}

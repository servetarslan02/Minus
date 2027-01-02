//! Akışta düşünme metnini yanıttan ayırır.


/// Akış sırasında `delta.content` içinden gelen `<think>...</think>` ve `<thought>...</thought>`
/// bloklarını (ASCII büyük/küçük harf duyarsız) parça sınırlarını (ör. `<thi` + `nk>`) bölmeden
/// ayıran ve Markdown kod çitleri (` ``` ` / `~~~`) içindeki literal etiketleri yok sayan durum makinesi.
#[derive(Debug)]
pub struct ThinkingStreamSplitter {
    pub(super) in_think: bool,
    pub(super) active_close_tag: &'static str,
    pub(super) pending: String,
    pub cut_thought_chars: Option<usize>,
    pub(super) thought_chars_emitted: usize,
    pub(super) in_code_fence: Option<(u8, usize)>,
    pub(super) at_line_start: bool,
    /// Bu satırda verilen ters tırnak sayısı; tekse satır içi kodun içindeyiz.
    pub(super) line_ticks: usize,
}

impl Default for ThinkingStreamSplitter {
    fn default() -> Self {
        Self::new(None)
    }
}

impl ThinkingStreamSplitter {
    pub fn new(cut_thought_chars: Option<usize>) -> Self {
        Self {
            in_think: false,
            active_close_tag: "</think>",
            pending: String::new(),
            cut_thought_chars,
            thought_chars_emitted: 0,
            in_code_fence: None,
            at_line_start: true,
            line_ticks: 0,
        }
    }

    /// Yeni bir akış parçasını işler; `(reasoning_delta, content_delta)` döner.
    pub fn push(&mut self, chunk: &str) -> (String, String) {
        self.pending.push_str(chunk);
        let mut reasoning = String::new();
        let mut content = String::new();

        loop {
            if self.in_think {
                if let Some(pos) = find_ascii_ci(&self.pending, self.active_close_tag) {
                    let part = self.pending[..pos].to_string();
                    self.emit_thought(&part, &mut reasoning);
                    self.pending.drain(..pos + self.active_close_tag.len());
                    self.in_think = false;
                    self.at_line_start = false;
                } else {
                    let keep = partial_tag_suffix_len_ci(&self.pending, self.active_close_tag);
                    let emit_len = self.pending.len() - keep;
                    if emit_len > 0 {
                        let part = self.pending[..emit_len].to_string();
                        self.emit_thought(&part, &mut reasoning);
                        self.pending.drain(..emit_len);
                    }
                    break;
                }
                continue;
            }

            if let Some((fchar, flen)) = self.in_code_fence {
                if self.pass_fence(fchar, flen, &mut content) {
                    continue;
                }
                break;
            }

            // Satır başında yeni bir Markdown kod çiti (``` veya ~~~) açılıyor mu?
            if self.at_line_start && !self.pending.is_empty() {
                if let Some(nl) = self.pending.find('\n') {
                    let line = &self.pending[..=nl];
                    if let Some((fchar, flen)) = parse_opening_fence_line(line) {
                        self.in_code_fence = Some((fchar, flen));
                        content.push_str(line);
                        self.pending.drain(..=nl);
                        self.at_line_start = true;
                        continue;
                    }
                } else if could_be_fence_prefix(&self.pending, None) {
                    break;
                }
            }

            // Satır içinde en erken <think> / <thought> / </think> / </thought> etiketini ara
            let next_tag = find_earliest_think_tag(&self.pending);
            let nl_pos = self.pending.find('\n');

            if let Some(go_on) = self.take_tag(next_tag, nl_pos, &mut content) {
                if go_on {
                    continue;
                }
                break;
            }

            if let Some(nl) = nl_pos {
                content.push_str(&self.pending[..=nl]);
                self.pending.drain(..=nl);
                self.at_line_start = true;
                self.line_ticks = 0;
                continue;
            }

            let keep = ["<think>", "<thought>", "</think>", "</thought>"]
                .iter()
                .map(|t| partial_tag_suffix_len_ci(&self.pending, t))
                .max()
                .unwrap_or(0);
            let emit_len = self.pending.len() - keep;
            if emit_len > 0 {
                let slice = &self.pending[..emit_len];
                self.at_line_start = slice.ends_with('\n');
                self.line_ticks += ticks(slice);
                content.push_str(slice);
                self.pending.drain(..emit_len);
            }
            break;
        }

        (reasoning, content)
    }

    /// Kod çiti içindeyken satırlar olduğu gibi geçer; yeni satır beklenirse `false`.
    fn pass_fence(&mut self, fchar: u8, flen: usize, content: &mut String) -> bool {
        // Kod çiti içindeyken tüm satırları normal içerik olarak geçir; kapanış çitini bekle.
        if let Some(nl) = self.pending.find('\n') {
            let line = &self.pending[..=nl];
            if self.at_line_start && is_closing_fence_line(line, fchar, flen) {
                self.in_code_fence = None;
            }
            content.push_str(line);
            self.pending.drain(..=nl);
            self.at_line_start = true;
            true
        } else {
            if self.at_line_start && could_be_fence_prefix(&self.pending, Some(fchar)) {
                return false;
            }
            if !self.pending.is_empty() {
                content.push_str(&self.pending);
                self.pending.clear();
                self.at_line_start = false;
            }
            false
        }
    }

    /// Satır sonundan önceki düşünme etiketi işlenir. `Some(false)`: devamı beklenmeli.
    fn take_tag(&mut self, next_tag: Option<(usize, usize, Option<&'static str>)>, nl_pos: Option<usize>, content: &mut String) -> Option<bool> {
        if let Some((tag_pos, tag_len, close_tag_opt)) = next_tag
            && nl_pos.map(|nl| tag_pos < nl).unwrap_or(true)
        {
            let before = &self.pending[..tag_pos];
            self.line_ticks += ticks(before);
            content.push_str(before);
            // `<think>` etiketini anlatan satır içi kod düşünme başlatmaz; kapanışı aynı satırda olmalı.
            let line = &self.pending[tag_pos + tag_len..nl_pos.unwrap_or(self.pending.len())];
            if self.line_ticks % 2 == 1 && (ticks(line) > 0 || nl_pos.is_none()) {
                if ticks(line) == 0 {
                    self.pending.drain(..tag_pos);
                    self.at_line_start = false;
                    return Some(false);
                }
                content.push_str(&self.pending[tag_pos..tag_pos + tag_len]);
                self.pending.drain(..tag_pos + tag_len);
                self.at_line_start = false;
                return Some(true);
            }
            self.pending.drain(..tag_pos + tag_len);
            if let Some(close_tag) = close_tag_opt {
                self.in_think = true;
                self.active_close_tag = close_tag;
            } else {
                // Başıboş </think> veya </thought> temizlendi
                self.at_line_start = false;
            }
            return Some(true);
        }
        None
    }

    pub fn flush(&mut self) -> (String, String) {
        let mut reasoning = String::new();
        let mut content = String::new();
        if !self.pending.is_empty() {
            let rem = std::mem::take(&mut self.pending);
            if self.in_think {
                self.emit_thought(&rem, &mut reasoning);
            } else {
                content.push_str(&rem);
            }
        }
        (reasoning, content)
    }

    pub(super) fn emit_thought(&mut self, text: &str, out: &mut String) {
        if let Some(limit) = self.cut_thought_chars {
            if self.thought_chars_emitted >= limit {
                return;
            }
            let remaining = limit - self.thought_chars_emitted;
            let taken: String = text.chars().take(remaining).collect();
            self.thought_chars_emitted += taken.chars().count();
            out.push_str(&taken);
        } else {
            self.thought_chars_emitted += text.chars().count();
            out.push_str(text);
        }
    }
}

pub(super) fn ticks(text: &str) -> usize {
    text.bytes().filter(|b| *b == b'`').count()
}

pub(super) fn find_ascii_ci(haystack: &str, needle_lower: &str) -> Option<usize> {
    let hb = haystack.as_bytes();
    let nb = needle_lower.as_bytes();
    if nb.is_empty() || hb.len() < nb.len() {
        return None;
    }
    for i in 0..=hb.len() - nb.len() {
        if haystack.is_char_boundary(i)
            && haystack.is_char_boundary(i + nb.len())
            && hb[i..i + nb.len()].eq_ignore_ascii_case(nb)
        {
            return Some(i);
        }
    }
    None
}

pub(super) fn find_earliest_think_tag(s: &str) -> Option<(usize, usize, Option<&'static str>)> {
    let candidates: [(&str, Option<&'static str>); 4] = [
        ("<think>", Some("</think>")),
        ("<thought>", Some("</thought>")),
        ("</think>", None),
        ("</thought>", None),
    ];
    let mut best: Option<(usize, usize, Option<&'static str>)> = None;
    for (tag, close_opt) in candidates {
        if let Some(pos) = find_ascii_ci(s, tag)
            && best.map(|b| pos < b.0).unwrap_or(true)
        {
            best = Some((pos, tag.len(), close_opt));
        }
    }
    best
}

pub(super) fn partial_tag_suffix_len_ci(s: &str, tag_lower: &str) -> usize {
    let max_k = (tag_lower.len() - 1).min(s.len());
    let sb = s.as_bytes();
    let tb = tag_lower.as_bytes();
    for k in (1..=max_k).rev() {
        let start = sb.len() - k;
        if s.is_char_boundary(start) && sb[start..].eq_ignore_ascii_case(&tb[..k]) {
            return k;
        }
    }
    0
}

pub(super) fn could_be_fence_prefix(s: &str, expected_char: Option<u8>) -> bool {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && i < 3 && b[i] == b' ' {
        i += 1;
    }
    if i >= b.len() {
        return true;
    }
    let ch = b[i];
    if let Some(exp) = expected_char {
        ch == exp
    } else {
        ch == b'`' || ch == b'~'
    }
}

pub(super) fn parse_opening_fence_line(line: &str) -> Option<(u8, usize)> {
    let b = line.as_bytes();
    let mut i = 0;
    while i < b.len() && i < 3 && b[i] == b' ' {
        i += 1;
    }
    if i >= b.len() || (b[i] != b'`' && b[i] != b'~') {
        return None;
    }
    let fchar = b[i];
    let mut flen = 0usize;
    while i + flen < b.len() && b[i + flen] == fchar {
        flen += 1;
    }
    if flen < 3 {
        return None;
    }
    if fchar == b'`' && b[i + flen..].contains(&b'`') {
        return None;
    }
    Some((fchar, flen))
}

pub(super) fn is_closing_fence_line(line: &str, fchar: u8, min_len: usize) -> bool {
    let b = line.as_bytes();
    let mut i = 0;
    while i < b.len() && i < 3 && b[i] == b' ' {
        i += 1;
    }
    let mut flen = 0usize;
    while i + flen < b.len() && b[i + flen] == fchar {
        flen += 1;
    }
    if flen < min_len {
        return false;
    }
    b[i + flen..]
        .iter()
        .all(|&c| matches!(c, b' ' | b'\t' | b'\r' | b'\n'))
}

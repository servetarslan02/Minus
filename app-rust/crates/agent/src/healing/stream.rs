use super::{
    extract_first_balanced_object, find_code_spans, find_think_spans, in_any_span,
    repair_relaxed_json, HealedToolCall,
};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, VecDeque};
fn parse_xml_function_call(snippet: &str) -> Option<HealedToolCall> {
    let fn_start = snippet.find("<function=")?;
    let after_eq = &snippet[fn_start + "<function=".len()..];
    let gt = after_eq.find('>')?;
    let name = after_eq[..gt].trim().trim_matches('"').trim_matches('\'').to_string();
    if name.is_empty() {
        return None;
    }
    let body = &after_eq[gt + 1..];
    let body_end = body.find("</function>").unwrap_or(body.len());
    let params_slice = &body[..body_end];

    let mut args = Map::new();
    let mut rest = params_slice;
    while let Some(p_start) = rest.find("<parameter=") {
        let after_p = &rest[p_start + "<parameter=".len()..];
        let Some(p_gt) = after_p.find('>') else { break };
        let key = after_p[..p_gt].trim().trim_matches('"').trim_matches('\'').to_string();
        let val_rest = &after_p[p_gt + 1..];
        let (val_raw, next_offset) = if let Some(p_end) = val_rest.find("</parameter>") {
            (&val_rest[..p_end], p_end + "</parameter>".len())
        } else {
            let next_p = val_rest.find("<parameter=").unwrap_or(val_rest.len());
            (&val_rest[..next_p], next_p)
        };
        let val_trimmed = val_raw.trim();
        // Metin alanları ("42" ya da JSON görünümlü dosya içeriği) sayıya/nesneye çevrilmez.
        let is_text = matches!(key.as_str(), "content" | "old_text" | "new_text" | "command" | "query" | "text" | "pattern" | "name" | "path");
        let parsed = if is_text { None } else { serde_json::from_str::<Value>(val_trimmed).ok() }
            .unwrap_or_else(|| Value::String(val_trimmed.to_string()));
        if !key.is_empty() {
            args.insert(key, parsed);
        }
        rest = &val_rest[next_offset..];
    }

    Some(HealedToolCall {
        name,
        arguments: Value::Object(args),
        healed: true,
        format: "xml_function",
    })
}

/// Metin içindeki tüm araç çağrılarını span-izole olarak çıkarır ve onarır:
/// - `<tool_call>...</tool_call>` (kapanış etiketi eksik olsa bile)
/// - `<function=...>...</function>` XML parametre formatı
/// - Gemma `call:name{...}` formatı
pub fn extract_healed_tool_calls(text: &str) -> Vec<HealedToolCall> {
    split_text_tool_calls(text).0
}

/// `extract_healed_tool_calls` ile aynı çağrılar ve metnin çağrı bloklarından arındırılmış hali.
pub fn split_text_tool_calls(text: &str) -> (Vec<HealedToolCall>, String) {
    let mut cuts: Vec<std::ops::Range<usize>> = Vec::new();
    let mut spans = find_code_spans(text);
    spans.extend(find_think_spans(text));
    let mut out = Vec::new();

    // 1) <tool_call> ... (</tool_call> opsiyonel)
    let mut search_from = 0usize;
    while let Some(rel) = text[search_from..].find("<tool_call>") {
        let start = search_from + rel;
        if in_any_span(start, &spans) {
            search_from = start + "<tool_call>".len();
            continue;
        }
        let content_start = start + "<tool_call>".len();
        let after = &text[content_start..];
        let next_open = after.find("<tool_call>");
        let end_rel = after.find("</tool_call>");
        let (snippet, advance) = match (end_rel, next_open) {
            (Some(e), Some(no)) if no < e => (&after[..no], content_start + no),
            (Some(e), _) => (&after[..e], content_start + e + "</tool_call>".len()),
            (None, Some(no)) => (&after[..no], content_start + no),
            (None, None) => (after, content_start + after.len()),
        };

        if let Some(xml_call) = parse_xml_function_call(snippet) {
            out.push(xml_call);
        } else if let Some(val) = repair_relaxed_json(snippet)
            && let Some(name) = val.get("name").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                let raw_args = match val.get("arguments").or_else(|| val.get("parameters")) {
                    Some(Value::String(s)) => match repair_relaxed_json(s) {
                        Some(parsed) => parsed,
                        None => {
                            eprintln!("[minus-agent] tool_call string arguments onarılamadı ({name})");
                            json!({ "_raw": s })
                        }
                    },
                    Some(v) => v.clone(),
                    None => json!({}),
                };
                let args = if raw_args.is_object() { raw_args } else { json!({}) };
                out.push(HealedToolCall {
                    name: name.to_string(),
                    arguments: args,
                    healed: true,
                    format: "tool_call_tag",
                });
            }
        search_from = advance.max(content_start);
        if out.len() > cuts.len() {
            cuts.push(start..search_from);
        }
    }

    // 2) Çıplak <function=...> blokları (<tool_call> dışında ise)
    if out.is_empty() {
        let mut idx = 0usize;
        while let Some(rel) = text[idx..].find("<function=") {
            let start = idx + rel;
            if in_any_span(start, &spans) {
                idx = start + "<function=".len();
                continue;
            }
            let slice = &text[start..];
            let end_rel = slice
                .find("</function>")
                .map(|p| p + "</function>".len())
                .unwrap_or_else(|| {
                    slice["<function=".len()..]
                        .find("<function=")
                        .map(|p| p + "<function=".len())
                        .unwrap_or(slice.len())
                });
            if let Some(call) = parse_xml_function_call(&slice[..end_rel]) {
                out.push(call);
                cuts.push(start..start + end_rel);
            }
            idx = start + end_rel.max(1);
        }
    }

    // 3) Gemma `call:tool_name{...}` formatı
    if out.is_empty() {
        let bytes = text.as_bytes();
        let mut idx = 0usize;
        while let Some(rel) = text[idx..].find("call:") {
            let start = idx + rel;
            if in_any_span(start, &spans) {
                idx = start + 5;
                continue;
            }
            // Kelime sınırı kontrolü: `recall:`, `syscall:` gibi ifadeleri dışla.
            if start > 0 && (bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'_') {
                idx = start + 5;
                continue;
            }
            let after = &text[start + 5..];
            if let Some(brace) = after.find('{') {
                let raw_name = &after[..brace];
                if !raw_name.contains('\n') && !raw_name.contains('\r') {
                    let name = raw_name.trim();
                    let valid_name = !name.is_empty()
                        && name
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '-');
                    if valid_name
                        && let Some(obj_str) = extract_first_balanced_object(&after[brace..])
                            && let Some(args) = repair_relaxed_json(obj_str)
                                && args.is_object() {
                                    out.push(HealedToolCall {
                                        name: name.to_string(),
                                        arguments: args,
                                        healed: true,
                                        format: "gemma_call",
                                    });
                                    idx = start + 5 + brace + obj_str.len();
                                    cuts.push(start..idx);
                                    continue;
                                }
                }
            }
            idx = start + 5;
        }
    }

    let mut clean = String::with_capacity(text.len());
    let mut at = 0;
    for cut in cuts {
        clean.push_str(&text[at..cut.start]);
        at = cut.end;
    }
    clean.push_str(&text[at..]);
    (out, clean)
}

/// Akışta metin olarak gelen araç çağrısını tur bitene kadar tutar; ekrana ve sese yalnızca gerçek yanıt gider.
#[derive(Default)]
pub struct ToolTagHold {
    held: String,
    holding: bool,
}

impl ToolTagHold {
    const MARKERS: [&'static str; 2] = ["<tool_call>", "<function="];

    /// Parçayı ekler, hemen gösterilebilecek kısmı döner.
    pub fn push(&mut self, delta: &str) -> String {
        self.held.push_str(delta);
        if self.holding {
            return String::new();
        }
        let cut = match Self::MARKERS.iter().filter_map(|m| self.held.find(m)).min() {
            Some(at) => {
                self.holding = true;
                at
            }
            // Parça sınırında bölünmüş işaret başlangıcını beklet.
            None => match self.held.rfind('<') {
                Some(at) if Self::MARKERS.iter().any(|m| m.starts_with(&self.held[at..])) => at,
                _ => self.held.len(),
            },
        };
        let rest = self.held.split_off(cut);
        std::mem::replace(&mut self.held, rest)
    }

    pub fn held_len(&self) -> usize {
        self.held.len()
    }
}

/// Akış sırasında `delta.content` içinden gelen `<think>...</think>` ve `<thought>...</thought>`
/// bloklarını (ASCII büyük/küçük harf duyarsız) parça sınırlarını (ör. `<thi` + `nk>`) bölmeden
/// ayıran ve Markdown kod çitleri (` ``` ` / `~~~`) içindeki literal etiketleri yok sayan durum makinesi.
#[derive(Debug)]
pub struct ThinkingStreamSplitter {
    in_think: bool,
    active_close_tag: &'static str,
    pending: String,
    pub cut_thought_chars: Option<usize>,
    thought_chars_emitted: usize,
    in_code_fence: Option<(u8, usize)>,
    at_line_start: bool,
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

            // Kod çiti içindeyken tüm satırları normal içerik olarak geçir; kapanış çitini bekle.
            if let Some((fchar, flen)) = self.in_code_fence {
                if let Some(nl) = self.pending.find('\n') {
                    let line = &self.pending[..=nl];
                    if self.at_line_start && is_closing_fence_line(line, fchar, flen) {
                        self.in_code_fence = None;
                    }
                    content.push_str(line);
                    self.pending.drain(..=nl);
                    self.at_line_start = true;
                    continue;
                } else {
                    if self.at_line_start && could_be_fence_prefix(&self.pending, Some(fchar)) {
                        break;
                    }
                    if !self.pending.is_empty() {
                        content.push_str(&self.pending);
                        self.pending.clear();
                        self.at_line_start = false;
                    }
                    break;
                }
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

            if let Some((tag_pos, tag_len, close_tag_opt)) = next_tag
                && nl_pos.map(|nl| tag_pos < nl).unwrap_or(true)
            {
                let before = &self.pending[..tag_pos];
                if !before.is_empty() {
                    content.push_str(before);
                }
                self.pending.drain(..tag_pos + tag_len);
                if let Some(close_tag) = close_tag_opt {
                    self.in_think = true;
                    self.active_close_tag = close_tag;
                } else {
                    // Başıboş </think> veya </thought> temizlendi
                    self.at_line_start = false;
                }
                continue;
            }

            if let Some(nl) = nl_pos {
                content.push_str(&self.pending[..=nl]);
                self.pending.drain(..=nl);
                self.at_line_start = true;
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
                content.push_str(slice);
                self.pending.drain(..emit_len);
            }
            break;
        }

        (reasoning, content)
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

    fn emit_thought(&mut self, text: &str, out: &mut String) {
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

fn find_ascii_ci(haystack: &str, needle_lower: &str) -> Option<usize> {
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

fn find_earliest_think_tag(s: &str) -> Option<(usize, usize, Option<&'static str>)> {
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

fn partial_tag_suffix_len_ci(s: &str, tag_lower: &str) -> usize {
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

fn could_be_fence_prefix(s: &str, expected_char: Option<u8>) -> bool {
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

fn parse_opening_fence_line(line: &str) -> Option<(u8, usize)> {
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

fn is_closing_fence_line(line: &str, fchar: u8, min_len: usize) -> bool {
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

const MAX_TOOL_COUNTS_ENTRIES: usize = 256;

/// Aynı araç + aynı argüman döngüsünü ve metin tekrarını algılayıp kesen koruyucu.
pub struct RepetitionGuard {
    max_same_tool_calls: usize,
    tool_counts: HashMap<String, usize>,
    tool_order: VecDeque<String>,
    last_sig: Option<String>,
    consecutive_same: usize,
    recent_lines: VecDeque<String>,
    line_buf: String,
}

fn is_stateful_observe_call(name: &str, args: &Value) -> bool {
    match name {
        "desktop_control" => {
            let sub = args.get("tool").and_then(|v| v.as_str()).unwrap_or("");
            matches!(
                sub,
                "capture_screenshot"
                    | "get_applications_and_windows_list"
                    | "get_window_tree"
                    | "validate_element"
                    | "wait_for_element"
                    | "delay"
            )
        }
        "browser_control" => {
            let sub = args.get("tool").and_then(|v| v.as_str()).unwrap_or("");
            matches!(
                sub,
                "browser_snapshot"
                    | "browser_take_screenshot"
                    | "browser_tabs"
                    | "browser_console_messages"
                    | "browser_network_requests"
                    | "browser_wait_for"
            )
        }
        "view_background_job" | "list_background_jobs" => true,
        _ => false,
    }
}

fn is_write_or_edit_tool(canon: &str) -> bool {
    matches!(
        canon,
        "write_file"
            | "edit_file"
            | "delete_file"
            | "move_file"
            | "copy_file"
            | "create_directory"
            | "powershell"
            | "note_write"
            | "memory_add"
            | "manage_todos"
    )
}

fn is_read_only_verification_sig(sig: &str) -> bool {
    let tool = sig.split("::").next().unwrap_or("");
    matches!(
        tool,
        "read_file"
            | "view_file"
            | "search_files"
            | "find_files"
            | "grep_search"
            | "find_by_name"
            | "list_directory"
            | "list_dir"
            | "note_read"
            | "memory_search"
            | "find_tool"
            | "read_skill"
    )
}

impl RepetitionGuard {
    pub fn new(max_same_tool_calls: usize) -> Self {
        Self {
            max_same_tool_calls: max_same_tool_calls.max(2),
            tool_counts: HashMap::new(),
            tool_order: VecDeque::with_capacity(MAX_TOOL_COUNTS_ENTRIES),
            last_sig: None,
            consecutive_same: 0,
            recent_lines: VecDeque::with_capacity(16),
            line_buf: String::new(),
        }
    }

    pub fn check_tool_call(&mut self, name: &str, args: &Value) -> Result<(), String> {
        let canon = name;
        let sig = format!("{canon}::{}", serde_json::to_string(args).unwrap_or_default());
        if self.last_sig.as_deref() == Some(sig.as_str()) {
            self.consecutive_same += 1;
        } else {
            self.last_sig = Some(sig.clone());
            self.consecutive_same = 1;
        }

        // Bir yazma/düzenleme aracı çalıştıktan sonra salt-okunur doğrulama sayaçlarını sıfırla
        // Dosya değiştiyse aynı komutu (ör. `cargo test`) yeniden çalıştırmak da meşrudur.
        if is_write_or_edit_tool(canon) {
            let edits_files = matches!(canon, "write_file" | "edit_file");
            let keep = |k: &str| {
                !is_read_only_verification_sig(k) && !(edits_files && k.starts_with("powershell::"))
            };
            self.tool_counts.retain(|k, _| keep(k));
            self.tool_order.retain(|k| keep(k));
        }

        // Ekran görüntüsü / UI ağacı / tarayıcı snapshot gibi durum gözlem çağrıları
        // araya başka bir eylem (tıklama, yazma, navigasyon) girdiğinde sıfırlanır;
        // yalnızca art arda aynı çağrı yapıldığında tekrar koruması tetiklenir.
        if is_stateful_observe_call(name, args) {
            if self.consecutive_same > self.max_same_tool_calls {
                return Err(format!(
                    "Tekrar koruması: '{name}' aracını araya başka işlem yapmadan aynı argümanlarla art arda {} kez çağırdın — tekrara girdin. Mevcut sonuçlarla ilerle veya farklı bir eylem dene.",
                    self.consecutive_same
                ));
            }
            return Ok(());
        }

        if let Some(cnt) = self.tool_counts.get_mut(&sig) {
            *cnt += 1;
            let val = *cnt;
            if val > self.max_same_tool_calls {
                return Err(format!(
                    "Tekrar koruması: '{name}' aracını aynı argümanlarla {val} kez çağırdın — tekrara girdin. Aynı çağrıyı yineleme; mevcut sonuçlarla ilerle veya farklı bir yaklaşım/araç dene."
                ));
            }
            return Ok(());
        }

        while self.tool_counts.len() >= MAX_TOOL_COUNTS_ENTRIES {
            if let Some(oldest) = self.tool_order.pop_front() {
                self.tool_counts.remove(&oldest);
            } else {
                break;
            }
        }
        self.tool_order.push_back(sig.clone());
        self.tool_counts.insert(sig, 1);
        Ok(())
    }

    /// Bağlam sıkıştırılınca eski sonuçlar görünmez olur; aynı çağrıyı yinelemek yeniden meşrudur.
    pub fn reset_calls(&mut self) {
        self.tool_counts.clear();
        self.tool_order.clear();
        self.last_sig = None;
        self.consecutive_same = 0;
    }

    pub fn clear_text_lines(&mut self) {
        self.recent_lines.clear();
        self.line_buf.clear();
    }

    /// Çıktıda ardışık aynı uzun satırların (≥24 karakter) 5+ kez tekrarını yakalar;
    /// parça sınırlarında bölünen satırları `line_buf` ile birleştirir.
    pub fn check_text_loop(&mut self, text: &str) -> Result<(), String> {
        self.line_buf.push_str(text);
        while let Some(nl) = self.line_buf.find('\n') {
            let raw_line: String = self.line_buf.drain(..=nl).collect();
            let trimmed = raw_line.trim();
            if trimmed.chars().count() < 24 {
                continue;
            }
            let same = self.recent_lines.iter().filter(|l| l.as_str() == trimmed).count();
            if same >= 4 {
                return Err("Tekrar koruması: aynı ifadeyi art arda tekrarlayarak döngüye girdin. Tekrarı bırak ve farklı bir ifadeyle kaldığın yerden devam et.".into());
            }
            if self.recent_lines.len() >= 12 {
                self.recent_lines.pop_front();
            }
            self.recent_lines.push_back(trimmed.to_string());
        }
        if self.line_buf.len() > 16_384 {
            let keep_from = self.line_buf.len() - 4096;
            let boundary = (keep_from..self.line_buf.len())
                .find(|&i| self.line_buf.is_char_boundary(i))
                .unwrap_or(self.line_buf.len());
            self.line_buf.drain(..boundary);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn span_isolation_ignores_code_blocks_and_inline_code() {
        let md = "Örnek:\n```xml\n<tool_call>{\"name\":\"powershell\",\"arguments\":{\"command\":\"rm\"}}</tool_call>\n```\nVe `<tool_call>{\"name\":\"read_file\"}</tool_call>` sadece metindir.";
        assert!(extract_healed_tool_calls(md).is_empty());
    }

    #[test]
    fn heals_relaxed_json_comments_single_quotes_trailing_commas_and_unclosed() {
        let cases = [
            "{\"a\": 1,}",
            "{'name': 'read_file', 'arguments': {'path': 'a.rs',},}",
            "```json\n// yorum\n{\"name\": \"note_read\", /* blok */ \"arguments\": {\"ad\": \"x.md\",}}\n```",
            "{\"name\": \"web_search\", \"arguments\": {\"query\": \"rust\"",
        ];
        for c in cases {
            assert!(repair_relaxed_json(c).is_some(), "onarılamadı: {c}");
        }
    }

    #[test]
    fn extracts_xml_function_and_gemma_and_unclosed_tool_call() {
        let xml = "<tool_call><function=read_file><parameter=path>Cargo.toml</parameter><parameter=limit>50</parameter></function></tool_call>";
        let c1 = extract_healed_tool_calls(xml);
        assert_eq!(c1.len(), 1);
        assert_eq!(c1[0].name, "read_file");
        assert_eq!(c1[0].arguments["limit"], json!(50));

        let unclosed = "Bakıyorum <tool_call>{\"name\":\"note_read\",\"arguments\":{\"ad\":\"plan.md\"}}";
        let c2 = extract_healed_tool_calls(unclosed);
        assert_eq!(c2.len(), 1);
        assert_eq!(c2[0].name, "note_read");

        let gemma = "Şimdi arıyorum call:web_search{'query': 'unsloth',}";
        let c3 = extract_healed_tool_calls(gemma);
        assert_eq!(c3.len(), 1);
        assert_eq!(c3[0].name, "web_search");
        assert_eq!(c3[0].arguments["query"], json!("unsloth"));
    }

    #[test]
    fn thinking_stream_splitter_handles_chunk_boundaries_and_stray_close() {
        let mut sp = ThinkingStreamSplitter::new(None);
        let (r1, c1) = sp.push("Ön <thi");
        let (r2, c2) = sp.push("nk>gizli plan</th");
        let (r3, c3) = sp.push("ink>Sonuç</think> tamam");
        let (r4, c4) = sp.flush();
        assert_eq!(format!("{r1}{r2}{r3}{r4}"), "gizli plan");
        assert_eq!(format!("{c1}{c2}{c3}{c4}"), "Ön Sonuç tamam");
    }

    #[test]
    fn repetition_guard_stops_tool_and_text_loops() {
        let mut g = RepetitionGuard::new(2);
        let a = json!({"path": "a.rs"});
        assert!(g.check_tool_call("read_file", &a).is_ok());
        assert!(g.check_tool_call("read_file", &a).is_ok());
        assert!(g.check_tool_call("read_file", &a).is_err());

        let loop_txt = "Bu cümle gereksiz yere kendini tekrar ediyor.\n".repeat(6);
        assert!(g.check_text_loop(&loop_txt).is_err());
    }

    #[test]
    fn edit_test_cycle_is_not_blocked_but_blind_repeats_are() {
        let mut g = RepetitionGuard::new(3);
        let test = json!({"command": "cargo test"});
        for i in 0..20 {
            assert!(g.check_tool_call("edit_file", &json!({"path": "a.rs", "old_text": i})).is_ok());
            assert!(g.check_tool_call("powershell", &test).is_ok(), "tur {i}");
        }
        for _ in 0..2 {
            assert!(g.check_tool_call("powershell", &test).is_ok());
        }
        assert!(g.check_tool_call("powershell", &test).is_err());
        g.reset_calls();
        assert!(g.check_tool_call("powershell", &test).is_ok());
    }

    #[test]
    fn heal_tool_arguments_utf8_error_does_not_panic_and_trailing_backslash_heals() {
        // 200. byte çok-baytlı Türkçe 'ş' karakterinin ortasına denk gelecek uzun bozuk girdi
        let bad = format!("{{{}}}", "ş".repeat(150));
        let err = super::super::heal_tool_arguments(&bad).unwrap_err();
        assert!(err.starts_with("JSON onarılamadı: "));

        // Trailing backslash ile kırpılan JSON string'i onarılabilmeli
        let truncated = r#"{"path": "C:\\Users\\"#;
        let (val, healed) = super::super::heal_tool_arguments(truncated).expect("trailing backslash onarılmalı");
        assert!(healed);
        assert_eq!(val["path"], json!("C:\\Users\\"));
    }

    #[test]
    fn extract_healed_tool_calls_handles_multiple_unclosed_bare_functions_and_thought_cap() {
        let bare = "<function=note_read><parameter=name>a.md</parameter><function=read_file><parameter=path>b.rs</parameter>";
        let calls = extract_healed_tool_calls(bare);
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].name, "note_read");
        assert_eq!(calls[0].arguments["name"], json!("a.md"));
        assert_eq!(calls[1].name, "read_file");
        assert_eq!(calls[1].arguments["path"], json!("b.rs"));

        let mut sp = ThinkingStreamSplitter::new(Some(5));
        let (r1, c1) = sp.push("<think>şğüöç12345</think>Yanıt");
        let (r2, c2) = sp.flush();
        assert_eq!(format!("{r1}{r2}"), "şğüöç");
        assert_eq!(format!("{c1}{c2}"), "Yanıt");
    }

    #[test]
    fn module11_healing_regressions_unclosed_followed_by_closed_and_non_object_args() {
        // P1-2 regresyon: ilk <tool_call> kapanmadan ikincisi gelirse ikisi de çıkarılmalı
        let mixed = "<tool_call>{\"name\":\"read_file\",\"arguments\":{\"path\":\"a.rs\"}}<tool_call>{\"name\":\"read_file\",\"arguments\":{\"path\":\"b.rs\"}}</tool_call>";
        let calls = extract_healed_tool_calls(mixed);
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].arguments["path"], json!("a.rs"));
        assert_eq!(calls[1].arguments["path"], json!("b.rs"));

        // P0-3 regresyon: nesne-dışı arguments (array/null) daima {} nesnesine normalize edilmeli
        let non_obj = "<tool_call>{\"name\":\"list_directory\",\"arguments\":[1,2,3]}</tool_call>";
        let c = extract_healed_tool_calls(non_obj);
        assert_eq!(c.len(), 1);
        assert!(c[0].arguments.is_object());

        // P1-1 regresyon: büyük harfli ```JSON çiti ve ':' sonrası kırpılma onarılmalı
        assert!(repair_relaxed_json("```JSON\n{\"a\": 1,}\n```").is_some());
        let trunc_colon = repair_relaxed_json("{\"path\":").expect("':' sonrası null tamamlanmalı");
        assert_eq!(trunc_colon["path"], Value::Null);
    }

    #[test]
    fn thinking_stream_splitter_handles_thought_case_insensitive_and_code_fences() {
        let mut sp = ThinkingStreamSplitter::new(None);
        let (r1, c1) = sp.push("Örnek:\n```xml\n<think>kod içi</think>\n```\n<THO");
        let (r2, c2) = sp.push("UGHT>gerçek düşünce</Thought>Yanıt");
        let (r3, c3) = sp.flush();
        assert_eq!(format!("{r1}{r2}{r3}"), "gerçek düşünce");
        assert_eq!(format!("{c1}{c2}{c3}"), "Örnek:\n```xml\n<think>kod içi</think>\n```\nYanıt");
    }

    #[test]
    fn repetition_guard_resets_readonly_after_write_bounds_map_and_buffers_split_lines() {
        let mut g = RepetitionGuard::new(2);
        let r_args = json!({"path": "main.rs"});
        assert!(g.check_tool_call("read_file", &r_args).is_ok());
        assert!(g.check_tool_call("read_file", &r_args).is_ok());
        // Yazma/düzenleme aracı salt-okunur doğrulama sayaçlarını sıfırlamalı
        assert!(g.check_tool_call("edit_file", &json!({"path": "main.rs"})).is_ok());
        assert!(g.check_tool_call("read_file", &r_args).is_ok());
        assert!(g.check_tool_call("read_file", &r_args).is_ok());

        // 256 üst sınırı: 300 farklı çağrı belleği şişirmemeli
        for i in 0..300 {
            let _ = g.check_tool_call("read_file", &json!({"path": format!("f_{i}.rs")}));
        }
        assert!(g.tool_counts.len() <= MAX_TOOL_COUNTS_ENTRIES);

        // Parça sınırlarında bölünmüş tekrar eden satırlar yakalanmalı
        let repeated = "Bu uzun satır parça sınırında bölünse bile yakalanmalıdır.";
        for _ in 0..4 {
            assert!(g.check_text_loop(&repeated[..15]).is_ok());
            assert!(g.check_text_loop(&format!("{}\n", &repeated[15..])).is_ok());
        }
        assert!(g.check_text_loop(&repeated[..15]).is_ok());
        assert!(g.check_text_loop(&format!("{}\n", &repeated[15..])).is_err());
    }

    #[test]
    fn find_think_spans_ignores_close_in_code_and_escapes_single_quote_controls() {
        let text = "<think>Plan `</think>` <tool_call>{\"name\":\"read_file\",\"arguments\":{\"path\":\"a.rs\"}}</tool_call> devam</think>";
        let calls = extract_healed_tool_calls(text);
        assert!(calls.is_empty(), "kod içindeki </think> bloğu erken kapatmamalı");

        let relaxed = "{'msg': 'satır1\nsatır2\x07zil'}";
        let repaired = repair_relaxed_json(relaxed).expect("tek tırnak + kontrol karakteri onarılmalı");
        assert_eq!(repaired["msg"], json!("satır1\nsatır2\x07zil"));
    }

    #[test]
    fn text_tool_calls_are_cut_from_text_and_held_from_stream() {
        let text = "Okuyorum. <tool_call>\n<function=note_write>\n<parameter=name>\na.md\n</parameter>\n<parameter=content>\n42\n</parameter>\n</function>\n</tool_call> Bitti.";
        let (calls, clean) = split_text_tool_calls(text);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].arguments, json!({"name": "a.md", "content": "42"}));
        assert_eq!(clean, "Okuyorum.  Bitti.");

        // Her olası parça sınırında yalnızca çağrı öncesi metin görünür.
        for n in 1..text.len() {
            if !text.is_char_boundary(n) { continue; }
            let mut hold = ToolTagHold::default();
            let shown = hold.push(&text[..n]) + &hold.push(&text[n..]);
            assert_eq!(shown, "Okuyorum. ", "sınır {n}");
            assert_eq!(shown.len() + hold.held_len(), text.len());
        }
        let mut plain = ToolTagHold::default();
        assert_eq!(plain.push("a < b, <div>") + &plain.push(" ve <t"), "a < b, <div> ve ");
        assert_eq!(plain.push("able>"), "<table>");

        // Kod bloğundaki örnek çağrı sayılmaz ve metinden silinmez.
        let doc = "```xml\n<tool_call>{\"name\":\"x\"}</tool_call>\n```";
        assert_eq!(split_text_tool_calls(doc).1, doc);
    }
}

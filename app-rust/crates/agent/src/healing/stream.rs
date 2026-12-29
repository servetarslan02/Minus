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
        let parsed = serde_json::from_str::<Value>(val_trimmed)
            .unwrap_or_else(|_| Value::String(val_trimmed.to_string()));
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
                    Some(Value::String(s)) => repair_relaxed_json(s).unwrap_or_else(|| json!({})),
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
                                    continue;
                                }
                }
            }
            idx = start + 5;
        }
    }

    out
}

/// Akış sırasında `delta.content` içinden gelen `<think>...</think>` bloklarını
/// parça sınırlarını (ör. `<thi` + `nk>`) bölmeden ayıran durum makinesi.
#[derive(Default, Debug)]
pub struct ThinkingStreamSplitter {
    in_think: bool,
    pending: String,
    pub cut_thought_chars: Option<usize>,
    thought_chars_emitted: usize,
}

impl ThinkingStreamSplitter {
    pub fn new(cut_thought_chars: Option<usize>) -> Self {
        Self {
            in_think: false,
            pending: String::new(),
            cut_thought_chars,
            thought_chars_emitted: 0,
        }
    }

    /// Yeni bir akış parçasını işler; `(reasoning_delta, content_delta)` döner.
    pub fn push(&mut self, chunk: &str) -> (String, String) {
        self.pending.push_str(chunk);
        let mut reasoning = String::new();
        let mut content = String::new();

        loop {
            if self.in_think {
                if let Some(pos) = self.pending.find("</think>") {
                    let part = self.pending[..pos].to_string();
                    self.emit_thought(&part, &mut reasoning);
                    self.pending.drain(..pos + "</think>".len());
                    self.in_think = false;
                } else {
                    let keep = partial_tag_suffix_len(&self.pending, "</think>");
                    let emit_len = self.pending.len() - keep;
                    if emit_len > 0 {
                        let part = self.pending[..emit_len].to_string();
                        self.emit_thought(&part, &mut reasoning);
                        self.pending.drain(..emit_len);
                    }
                    break;
                }
            } else {
                // Başıboş </think> etiketini temizle
                if let Some(stray) = self.pending.find("</think>") {
                    let open_pos = self.pending.find("<think>");
                    if open_pos.map(|o| stray < o).unwrap_or(true) {
                        content.push_str(&self.pending[..stray]);
                        self.pending.drain(..stray + "</think>".len());
                        continue;
                    }
                }
                if let Some(pos) = self.pending.find("<think>") {
                    content.push_str(&self.pending[..pos]);
                    self.pending.drain(..pos + "<think>".len());
                    self.in_think = true;
                } else {
                    let keep = partial_tag_suffix_len(&self.pending, "<think>")
                        .max(partial_tag_suffix_len(&self.pending, "</think>"));
                    let emit_len = self.pending.len() - keep;
                    if emit_len > 0 {
                        content.push_str(&self.pending[..emit_len]);
                        self.pending.drain(..emit_len);
                    }
                    break;
                }
            }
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

fn partial_tag_suffix_len(s: &str, tag: &str) -> usize {
    let max_k = (tag.len() - 1).min(s.len());
    for k in (1..=max_k).rev() {
        if s.is_char_boundary(s.len() - k) && s.ends_with(&tag[..k]) {
            return k;
        }
    }
    0
}

/// Aynı araç + aynı argüman döngüsünü ve metin tekrarını algılayıp kesen koruyucu.
pub struct RepetitionGuard {
    max_same_tool_calls: usize,
    tool_counts: HashMap<String, usize>,
    last_sig: Option<String>,
    consecutive_same: usize,
    recent_lines: VecDeque<String>,
}

fn is_stateful_observe_call(name: &str, args: &Value) -> bool {
    match name {
        "desktop_control" | "masaustu_kontrol" => {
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
        "browser_control" | "tarayici_kontrol" => {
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

fn canonical_rep_tool_name(name: &str) -> &str {
    match name {
        "dosya_oku" => "read_file",
        "dosya_duzenle" => "edit_file",
        "dosya_yaz" => "write_file",
        "dosya_ara" => "search_files",
        "dizin_listele" => "list_directory",
        "tarayici_kontrol" => "browser_control",
        "masaustu_kontrol" => "desktop_control",
        "hafiza_ara" => "memory_search",
        "hafiza_ekle" => "memory_add",
        "arac_bul" => "find_tool",
        "beceri_oku" => "read_skill",
        "not_oku" => "note_read",
        "not_yaz" => "note_write",
        "todo_yonet" | "todo" => "manage_todos",
        other => other,
    }
}

impl RepetitionGuard {
    pub fn new(max_same_tool_calls: usize) -> Self {
        Self {
            max_same_tool_calls: max_same_tool_calls.max(2),
            tool_counts: HashMap::new(),
            last_sig: None,
            consecutive_same: 0,
            recent_lines: VecDeque::with_capacity(16),
        }
    }

    pub fn check_tool_call(&mut self, name: &str, args: &Value) -> Result<(), String> {
        let canon = canonical_rep_tool_name(name);
        let sig = format!("{canon}::{}", serde_json::to_string(args).unwrap_or_default());
        if self.last_sig.as_deref() == Some(sig.as_str()) {
            self.consecutive_same += 1;
        } else {
            self.last_sig = Some(sig.clone());
            self.consecutive_same = 1;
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

        let cnt = self.tool_counts.entry(sig).or_insert(0);
        *cnt += 1;
        if *cnt > self.max_same_tool_calls {
            return Err(format!(
                "Tekrar koruması: '{name}' aracını aynı argümanlarla {} kez çağırdın — tekrara girdin. Aynı çağrıyı yineleme; mevcut sonuçlarla ilerle veya farklı bir yaklaşım/araç dene.",
                *cnt
            ));
        }
        Ok(())
    }

    pub fn clear_text_lines(&mut self) {
        self.recent_lines.clear();
    }

    /// Çıktıda ardışık aynı uzun satırların (≥24 karakter) 5+ kez tekrarını yakalar.
    pub fn check_text_loop(&mut self, text: &str) -> Result<(), String> {
        for line in text.lines() {
            let trimmed = line.trim();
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
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn span_isolation_ignores_code_blocks_and_inline_code() {
        let md = "Örnek:\n```xml\n<tool_call>{\"name\":\"powershell\",\"arguments\":{\"command\":\"rm\"}}</tool_call>\n```\nVe `<tool_call>{\"name\":\"dosya_oku\"}</tool_call>` sadece metindir.";
        assert!(extract_healed_tool_calls(md).is_empty());
    }

    #[test]
    fn heals_relaxed_json_comments_single_quotes_trailing_commas_and_unclosed() {
        let cases = [
            "{\"a\": 1,}",
            "{'name': 'dosya_oku', 'arguments': {'path': 'a.rs',},}",
            "```json\n// yorum\n{\"name\": \"not_oku\", /* blok */ \"arguments\": {\"ad\": \"x.md\",}}\n```",
            "{\"name\": \"web_search\", \"arguments\": {\"query\": \"rust\"",
        ];
        for c in cases {
            assert!(repair_relaxed_json(c).is_some(), "onarılamadı: {c}");
        }
    }

    #[test]
    fn extracts_xml_function_and_gemma_and_unclosed_tool_call() {
        let xml = "<tool_call><function=dosya_oku><parameter=path>Cargo.toml</parameter><parameter=limit>50</parameter></function></tool_call>";
        let c1 = extract_healed_tool_calls(xml);
        assert_eq!(c1.len(), 1);
        assert_eq!(c1[0].name, "dosya_oku");
        assert_eq!(c1[0].arguments["limit"], json!(50));

        let unclosed = "Bakıyorum <tool_call>{\"name\":\"not_oku\",\"arguments\":{\"ad\":\"plan.md\"}}";
        let c2 = extract_healed_tool_calls(unclosed);
        assert_eq!(c2.len(), 1);
        assert_eq!(c2[0].name, "not_oku");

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
        assert!(g.check_tool_call("dosya_oku", &a).is_ok());
        assert!(g.check_tool_call("read_file", &a).is_ok());
        assert!(g.check_tool_call("dosya_oku", &a).is_err());

        let loop_txt = "Bu cümle gereksiz yere kendini tekrar ediyor.\n".repeat(6);
        assert!(g.check_text_loop(&loop_txt).is_err());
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
        let bare = "<function=not_oku><parameter=ad>a.md</parameter><function=dosya_oku><parameter=path>b.rs</parameter>";
        let calls = extract_healed_tool_calls(bare);
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].name, "not_oku");
        assert_eq!(calls[0].arguments["ad"], json!("a.md"));
        assert_eq!(calls[1].name, "dosya_oku");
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
}

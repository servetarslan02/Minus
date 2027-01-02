//! Metin içine yazılmış araç çağrılarını ayıklar.

use super::*;

pub(super) const TOOL_OPEN: &str = "<tool_call>";

pub(super) const TOOL_CLOSE: &str = "</tool_call>";

pub(super) const FUNCTION_OPEN: &str = "<function=";

pub(super) const FUNCTION_CLOSE: &str = "</function>";

pub(super) const PARAM_OPEN: &str = "<parameter=";

pub(super) const PARAM_CLOSE: &str = "</parameter>";

pub(super) fn unquoted(raw: &str) -> &str {
    raw.trim().trim_matches('"').trim_matches('\'')
}

/// Değerin bittiği yer: ardından biçimin sürdüğü ilk kapanış. İçerikte geçen `</parameter>` değeri kesmez.
/// `(ham değer, tüketilen bayt, yarıda mı kesildi)`.
pub(super) fn parameter_value(rest: &str) -> (&str, usize, bool) {
    let goes_on = |tail: &str| {
        let tail = tail.trim_start();
        tail.is_empty() || [PARAM_OPEN, FUNCTION_CLOSE, TOOL_CLOSE, TOOL_OPEN, FUNCTION_OPEN].iter().any(|m| tail.starts_with(m))
    };
    let closes: Vec<usize> = rest.match_indices(PARAM_CLOSE).map(|(at, _)| at).collect();
    let fits = |at: &usize| goes_on(&rest[at + PARAM_CLOSE.len()..]);
    // Değer kendi satırlarında yazıldıysa kapanış da kendi satırındadır.
    let own_line = |at: &usize| rest.starts_with(['\n', '\r']) && rest[..*at].ends_with('\n');
    let end = closes.iter().find(|at| own_line(at) && fits(at)).or_else(|| closes.iter().find(|at| fits(at))).or(closes.first());
    if let Some(&end) = end {
        return (&rest[..end], end + PARAM_CLOSE.len(), false);
    }
    match [PARAM_OPEN, FUNCTION_CLOSE, TOOL_CLOSE].iter().filter_map(|m| rest.find(m)).min() {
        Some(end) => (&rest[..end], end, false),
        None => (rest, rest.len(), true),
    }
}

/// Dosya içeriği ve düzenleme metni boşluğuyla birlikte korunur: biçimin eklediği tek satır sonu dışında kırpılmaz.
pub(super) fn parameter_json(key: &str, raw: &str) -> Value {
    match key {
        "content" | "old_text" | "new_text" | "command" | "query" | "text" | "pattern" => {
            let body = raw.strip_prefix("\r\n").or_else(|| raw.strip_prefix('\n')).unwrap_or(raw);
            json!(body.strip_suffix("\r\n").or_else(|| body.strip_suffix('\n')).unwrap_or(body))
        }
        "name" | "path" => json!(raw.trim()),
        _ => serde_json::from_str(raw.trim()).unwrap_or_else(|_| json!(raw.trim())),
    }
}

/// `<function=ad><parameter=x>...</parameter></function>`; `text` bu işaretle başlar. Çağrı ve tüketilen bayt.
pub(super) fn xml_call(text: &str) -> Option<(HealedToolCall, usize)> {
    let name_end = text.find('>')?;
    let name = unquoted(&text[FUNCTION_OPEN.len()..name_end]);
    if name.is_empty() || name.contains(['<', '\n']) {
        return None;
    }
    let mut args = Map::new();
    let (mut at, mut cut) = (name_end + 1, false);
    let closed = loop {
        let rest = &text[at..];
        let body = rest.trim_start();
        at += rest.len() - body.len();
        if let Some(tail) = body.strip_prefix(PARAM_OPEN) {
            let Some(key_end) = tail.find('>') else {
                cut = true;
                at = text.len();
                break false;
            };
            let key = unquoted(&tail[..key_end]);
            let (raw, used, is_cut) = parameter_value(&tail[key_end + 1..]);
            if !key.is_empty() {
                args.insert(key.to_string(), parameter_json(key, raw));
            }
            at += PARAM_OPEN.len() + key_end + 1 + used;
            cut |= is_cut;
        } else if body.starts_with(FUNCTION_CLOSE) {
            at += FUNCTION_CLOSE.len();
            break true;
        } else if let Some(next) = body.find(PARAM_OPEN).filter(|next| body.find(FUNCTION_CLOSE).is_some_and(|end| *next < end)) {
            // Parametreler arasındaki açıklama yok sayılır.
            at += next;
        } else {
            break body.starts_with(TOOL_CLOSE);
        }
    };
    // Parametresiz ve kapanmamış biçim düz yazıdaki bir anlatımdır.
    if args.is_empty() && !closed && !cut {
        return None;
    }
    let call = HealedToolCall {
        name: name.to_string(),
        arguments: Value::Object(args),
        healed: true,
        format: "xml_function",
        error: cut.then(|| CUT_MESSAGE.to_string()),
        open: !closed && text[at..].trim().is_empty(),
    };
    Some((call, at))
}

pub(super) fn json_call(value: &Value, ending: Ending) -> Option<HealedToolCall> {
    let value = value.get("function").filter(|f| f.is_object()).unwrap_or(value);
    let name = value.get("name")?.as_str().filter(|n| !n.is_empty())?;
    let not_object = || (json!({}), Some("Araç argümanları bir JSON nesnesi olmalı.".to_string()));
    let (arguments, error) = match value.get("arguments").or_else(|| value.get("parameters")) {
        None | Some(Value::Null) => (json!({}), None),
        Some(Value::String(text)) if text.trim().is_empty() => (json!({}), None),
        Some(Value::String(text)) => match parse_relaxed(text) {
            Some((_, Ending::Cut)) => (json!({ "_raw": text }), Some(CUT_MESSAGE.to_string())),
            Some((args, _)) if args.is_object() => (args, None),
            Some(_) => not_object(),
            None => (json!({ "_raw": text }), Some("Araç argümanları geçerli JSON değil.".to_string())),
        },
        Some(args) if args.is_object() => (args.clone(), None),
        Some(_) => not_object(),
    };
    let error = if ending == Ending::Cut { Some(CUT_MESSAGE.to_string()) } else { error };
    Some(HealedToolCall { name: name.to_string(), arguments, healed: true, format: "tool_call_tag", error, open: ending != Ending::Complete })
}

/// `<tool_call>` işaretinden sonrası: bir ya da daha çok çağrı ve tüketilen bayt.
pub(super) fn tagged_calls(body: &str) -> (Vec<HealedToolCall>, usize) {
    let mut calls = Vec::new();
    let mut at = 0;
    loop {
        let rest = &body[at..];
        let inner = rest.trim_start();
        let start = at + rest.len() - inner.len();
        // Biçimi ilk işaret belirler: JSON içindeki örnek `<function=` metni çağrının yerine geçmez.
        let found = if inner.starts_with(FUNCTION_OPEN) {
            xml_call(inner)
        } else if inner.starts_with('{') {
            extract_first_balanced_object(inner)
                .and_then(|object| Some((json_call(&parse_relaxed(object)?.0, Ending::Complete)?, object.len())))
        } else {
            None
        };
        match found {
            Some((call, used)) => {
                calls.push(call);
                at = start + used;
            }
            None => break,
        }
    }
    let end = [TOOL_CLOSE, TOOL_OPEN].iter().filter_map(|m| body[at..].find(m)).min().map_or(body.len(), |p| at + p);
    let closed = body[end..].starts_with(TOOL_CLOSE);
    let between = &body[at..end];
    if calls.is_empty() {
        let loose = match between.find(FUNCTION_OPEN).filter(|_| !between.trim_start().starts_with(['{', '`'])) {
            Some(start) => xml_call(&body[start..]).map(|(call, _)| call),
            None => parse_relaxed(between).and_then(|(value, ending)| json_call(&value, if closed && ending == Ending::Open { Ending::Complete } else { ending })),
        };
        calls.extend(loose);
        at = end;
    }
    // Kapanış işareti ve önündeki fazladan parantez ya da çit çağrıya aittir.
    if closed && body[at..end].trim().chars().all(|c| matches!(c, '}' | '`' | ',' | ']')) {
        at = end + TOOL_CLOSE.len();
    }
    (calls, at)
}

/// Gemma'nın `call:ad{...}` biçimi; `text` bu işaretle başlar.
pub(super) fn gemma_call(text: &str) -> Option<(HealedToolCall, usize)> {
    let after = &text["call:".len()..];
    let brace = after.find('{')?;
    let name = after[..brace].trim();
    let valid = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-');
    if name.is_empty() || !name.chars().all(valid) || after[..brace].contains('\n') {
        return None;
    }
    let call = |arguments: Value, error: Option<String>| HealedToolCall { name: name.to_string(), arguments, healed: true, format: "gemma_call", open: error.is_some(), error };
    let Some(object) = extract_first_balanced_object(&after[brace..]) else {
        let cut = after[brace..].trim_start_matches('{').trim_start().starts_with(['"', '\'']);
        return cut.then(|| (call(json!({}), Some(CUT_MESSAGE.to_string())), text.len()));
    };
    let (args, _) = parse_relaxed(object).filter(|(args, _)| args.is_object())?;
    Some((call(args, None), "call:".len() + brace + object.len()))
}

/// Metin içindeki araç çağrılarını çıkarır ve onarır: `<tool_call>` (kapanışı eksik olsa da), `<function=...>` ve
/// Gemma'nın `call:ad{...}` biçimi. Kod, alıntı ve düşünme içindeki örnekler çağrı değildir.
pub fn extract_healed_tool_calls(text: &str) -> Vec<HealedToolCall> {
    split_text_tool_calls(text).0
}

/// `extract_healed_tool_calls` ile aynı çağrılar ve metnin çağrı bloklarından arındırılmış hali.
pub fn split_text_tool_calls(text: &str) -> (Vec<HealedToolCall>, String) {
    let mut cuts: Vec<std::ops::Range<usize>> = Vec::new();
    let mut out = Vec::new();
    let mut at = 0;
    // Çağrının içindeki kod çitleri sonrasını etkilemesin diye aralıklar her çağrıdan sonra yeniden çıkarılır.
    'calls: while at < text.len() {
        let rest = &text[at..];
        let mut markers = rest.match_indices('<').map(|(p, _)| p).filter(|p| rest[*p..].starts_with(TOOL_OPEN) || rest[*p..].starts_with(FUNCTION_OPEN)).peekable();
        if markers.peek().is_none() {
            break;
        }
        let spans = literal_spans(rest);
        for start in markers.filter(|p| !in_any_span(*p, &spans)) {
            let (calls, used) = match rest[start..].strip_prefix(TOOL_OPEN) {
                Some(body) => {
                    let (calls, used) = tagged_calls(body);
                    (calls, TOOL_OPEN.len() + used)
                }
                None => xml_call(&rest[start..]).map_or((Vec::new(), 0), |(call, used)| (vec![call], used)),
            };
            if !calls.is_empty() {
                out.extend(calls);
                cuts.push(at + start..at + start + used);
                at += start + used;
                continue 'calls;
            }
        }
        break;
    }
    if out.is_empty() && text.contains("call:") {
        let spans = literal_spans(text);
        let mut next = 0;
        for (start, _) in text.match_indices("call:") {
            let boundary = !text[..start].ends_with(|c: char| c.is_alphanumeric() || c == '_');
            if start < next || !boundary || in_any_span(start, &spans) {
                continue;
            }
            let Some((call, used)) = gemma_call(&text[start..]) else { continue };
            let end = start + used;
            // Cümle içinde anlatılan `call:ad{...}` çağrı değildir; gerçek çağrı satırın başında ya da sonunda durur.
            let before = text[..start].rsplit('\n').next().unwrap_or_default().trim();
            let after = text[end..].split('\n').next().unwrap_or_default().trim();
            let starts_line = before.is_empty() || before.ends_with('>');
            let ends_line = after.is_empty() || after.starts_with("call:") || after.starts_with('<');
            if starts_line || (ends_line && call.error.is_none()) {
                out.push(call);
                cuts.push(start..end);
                next = end;
            }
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
    pub(super) held: String,
    pub(super) holding: bool,
}

impl ToolTagHold {
    pub(super) const MARKERS: [&'static str; 2] = ["<tool_call>", "<function="];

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

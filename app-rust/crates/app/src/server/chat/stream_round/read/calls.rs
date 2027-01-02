//! Biten yanıttan araç çağrılarının toplanması.

use super::*;

/// Biten yanıttan çıkan metin ve çağrılar.
pub(super) struct Collected {
    pub(super) round_text: String,
    pub(super) finish_reason: Option<String>,
    pub(super) calls_to_run: Vec<(String, String, Value, Option<String>)>,
}

/// Biten yanıttaki yapısal ve metin biçimli araç çağrılarını toplar; metin döngüye girdiyse turu keser.
#[allow(clippy::too_many_arguments)]
pub(super) fn collect_calls(job_bg: &Arc<StreamJob>, round: usize, round_text: String, last_finish_reason: Option<String>, tag_hold: minus_agent::ToolTagHold, mut think_splitter: ThinkingStreamSplitter, tc_acc: std::collections::BTreeMap<usize, (String, String, String)>, full_text: &mut String, full_reasoning: &mut String, rep_guard: &mut RepetitionGuard, sentence_buf: &mut minus_audio::SentenceStreamBuffer, total_tool_healed: &mut u32, total_tool_errors: &mut u32) -> Result<Collected, Box<StreamRoundOutcome>> {
    let (round_text, text_calls) = flush_tail(job_bg, round_text, &last_finish_reason, tag_hold, &mut think_splitter, full_text, full_reasoning, rep_guard, sentence_buf)?;
    // Uzunluk sınırında biten yanıtın son çağrısı eksik olabilir: onarılan değil, yalnızca tam gelen çalışır.
    let length_cut = last_finish_reason.as_deref() == Some("length");
    let last_call = tc_acc.keys().next_back().copied();
    let mut calls_to_run = native_calls(tc_acc, round, length_cut, last_call, total_tool_healed, total_tool_errors);
    let has_native = !calls_to_run.is_empty();
    let mut from_text = Vec::new();
    for (idx, tc) in text_calls.into_iter().enumerate() {
        // `call:ad{...}` düz yazıda da geçebilir; yapısal çağrı varken yalnızca etiketli biçim sayılır.
        let ambiguous = has_native && tc.format == "gemma_call";
        if ambiguous || calls_to_run.iter().any(|(_, n, a, _)| *n == tc.name && *a == tc.arguments) {
            continue;
        }
        if tc.healed {
            *total_tool_healed += 1;
        }
        let error = tc.error.or_else(|| (length_cut && tc.open).then(|| "yanıt uzunluk sınırında kesildi, çağrı çalıştırılmadı; içeriği daha küçük parçalara böl".to_string()));
        if error.is_some() {
            *total_tool_errors += 1;
        }
        from_text.push((format!("call_{round}_t{idx}"), tc.name, tc.arguments, error.map(|e| format!("Hata: {e}"))));
    }
    // Metin, yapısal çağrılardan önce üretilir; yürütme sırası da öyle.
    calls_to_run.splice(0..0, from_text);
    screen_calls(&mut calls_to_run, rep_guard, total_tool_healed, total_tool_errors);
    Ok(Collected { round_text, finish_reason: last_finish_reason, calls_to_run })
}

/// Yapısal araç çağrıları; bozuk argümanlar onarılır ya da hata olarak döner.
fn native_calls(tc_acc: std::collections::BTreeMap<usize, (String, String, String)>, round: usize, length_cut: bool, last_call: Option<usize>, total_tool_healed: &mut u32, total_tool_errors: &mut u32) -> Vec<(String, String, Value, Option<String>)> {
    let mut calls_to_run: Vec<(String, String, Value, Option<String>)> = Vec::new();
    for (idx, (id, nm, arg_str)) in tc_acc {
        let call_id = if id.is_empty() {
            format!("call_{}_{}", round, idx)
        } else {
            id
        };
        let healed_args = heal_tool_arguments(&arg_str).and_then(|(v, healed)| {
            let cut = length_cut && healed && Some(idx) == last_call;
            if cut { Err("yanıt uzunluk sınırında kesildi, çağrı çalıştırılmadı; içeriği daha küçük parçalara böl".to_string()) } else { Ok((v, healed)) }
        });
        match healed_args {
            Ok((v, healed)) => {
                if healed {
                    *total_tool_healed += 1;
                }
                calls_to_run.push((call_id, nm, v, None));
            }
            Err(e) => {
                *total_tool_errors += 1;
                let err_msg = format!(
                    "Hata: Araç argümanları geçerli JSON değil ({nm}): {e}. Ham veri: {}",
                    truncate_utf8_chars(&arg_str, 400)
                );
                calls_to_run.push((call_id, nm, json!({}), Some(err_msg)));
            }
        }
    }
    calls_to_run
}

/// Uzman çağrıları açılır; kopyalanan işaretler ve yinelenen çağrılar reddedilir.
fn screen_calls(calls_to_run: &mut [(String, String, Value, Option<String>)], rep_guard: &mut RepetitionGuard, total_tool_healed: &mut u32, total_tool_errors: &mut u32) {
    // KV-Cache-Safe call_expert_tool gateway unwrap
    // Unwrap BEFORE repetition guard so distinct inner tools aren't conflated.
    for entry in calls_to_run.iter_mut() {
        if entry.1 == tool::CALL_EXPERT_TOOL && entry.3.is_none() {
            match unwrap_expert_call(&entry.2) {
                Ok((name, args, healed)) => {
                    if healed {
                        *total_tool_healed += 1;
                    }
                    entry.1 = name;
                    entry.2 = args;
                }
                Err(e) => {
                    *total_tool_errors += 1;
                    entry.3 = Some(e);
                }
            }
        }
        if entry.3.is_none()
            && let Some(copied) = minus_agent::context::copied_mark_error(&entry.2) {
                *total_tool_errors += 1;
                entry.3 = Some(copied);
            }
        if entry.3.is_none()
            && let Err(loop_err) = rep_guard.check_tool_call(&entry.1, &entry.2) {
                *total_tool_errors += 1;
                entry.3 = Some(loop_err);
            }
    }
}

type Flushed = (String, Vec<minus_agent::healing::HealedToolCall>);

/// Akışın tamponda kalanı yazılır; metin biçimindeki araç çağrıları ayrılır.
#[allow(clippy::too_many_arguments)]
fn flush_tail(job_bg: &Arc<StreamJob>, mut round_text: String, last_finish_reason: &Option<String>, tag_hold: minus_agent::ToolTagHold, think_splitter: &mut ThinkingStreamSplitter, full_text: &mut String, full_reasoning: &mut String, rep_guard: &mut RepetitionGuard, sentence_buf: &mut minus_audio::SentenceStreamBuffer) -> Result<Flushed, Box<StreamRoundOutcome>> {
    let push = |b: Bytes| push_sse_event(job_bg, b);
    // Native delta.tool_calls (relaxed_json onarımıyla) veya span-izole çok formatlı fallback
    let (fl_r, fl_c) = think_splitter.flush();
    if !fl_r.is_empty() {
        push_bounded_str(full_reasoning, &fl_r, MAX_ACCUMULATED_TEXT_BYTES);
        let ev = json!({
            "type": "agent_choice_reasoning",
            "content": fl_r
        });
        push(Bytes::from(minus_core::sse_data(&ev)));
    }
    push_bounded_str(&mut round_text, &fl_c, MAX_ACCUMULATED_TEXT_BYTES);
    // Model aynı turda hem yapısal hem metin biçiminde çağrı verebilir; metin olanlar da çalışır.
    let shown = round_text.len().saturating_sub(tag_hold.held_len() + fl_c.len());
    let (text_calls, clean_text) = minus_agent::split_text_tool_calls(&round_text);
    let head = round_text.get(..shown).unwrap_or_default();
    let fl_c = clean_text.strip_prefix(head).map_or(fl_c, str::to_string);
    round_text = clean_text;
    if !fl_c.trim().is_empty() {
        push_bounded_str(full_text, &fl_c, MAX_ACCUMULATED_TEXT_BYTES);
        let ev = json!({
            "type": "agent_choice",
            "content": fl_c
        });
        push(Bytes::from(minus_core::sse_data(&ev)));
        for s in sentence_buf.push(&fl_c) {
            if let Err(loop_err) = rep_guard.check_text_loop(&s) {
                rep_guard.clear_text_lines();
                return Err(Box::new(StreamRoundOutcome {
                    round_text,
                    calls_to_run: Vec::new(),
                    should_break: false,
                    context_overflow: false,
                    error: None,
                    finish_reason: last_finish_reason.clone(),
                    text_loop_warning: Some(loop_err),
                }));
            }
            let ev_s = json!({
                "type": "tts_sentence",
                "sentence": s
            });
            push(Bytes::from(minus_core::sse_data(&ev_s)));
        }
    }
    Ok((round_text, text_calls))
}

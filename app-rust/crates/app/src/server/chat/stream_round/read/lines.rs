//! Akış satırlarının işlenmesi.

use super::*;

/// Bir turda akıştan biriken her şey.
pub(super) struct StreamAcc {
    pub(super) round_text: String,
    pub(super) tag_hold: minus_agent::ToolTagHold,
    pub(super) think_splitter: ThinkingStreamSplitter,
    pub(super) tc_acc: std::collections::BTreeMap<usize, (String, String, String)>,
    pub(super) current_sse_event: Option<String>,
    pub(super) stream_error: Option<StreamError>,
    pub(super) saw_done_or_finish: bool,
    pub(super) text_loop_warning: Option<String>,
    pub(super) last_finish_reason: Option<String>,
    pub(super) first_tok_at: Option<std::time::Instant>,
    pub(super) last_decode_ms: f64,
    pub(super) gen_chars: usize,
    pub(super) gen_chunks: u64,
    pub(super) last_gen_tok_est: u64,
}

/// Görünen yanıtın yazıldığı yerler.
pub(super) struct Sink<'a> {
    pub(super) full_text: &'a mut String,
    pub(super) full_reasoning: &'a mut String,
    pub(super) rep_guard: &'a mut RepetitionGuard,
    pub(super) sentence_buf: &'a mut minus_audio::SentenceStreamBuffer,
}

/// Canlı ölçüm için isteğin başlangıç bilgileri.
pub(super) struct RequestClock<'a> {
    pub(super) state_bg: &'a Arc<AppState>,
    pub(super) backend_base: &'a str,
    pub(super) cloud_provider: Option<&'a minus_agent::cloud::CloudProviderConfig>,
    pub(super) req_start: std::time::Instant,
    pub(super) uncached_prompt_tok: u64,
}

/// Akışın tek bir satırını işler.
pub(super) fn read_line(acc: &mut StreamAcc, job_bg: &Arc<StreamJob>, clock: &RequestClock, sink: &mut Sink, turn_telem: &mut UsageTelemetry, round: usize, line: &str) {
    let push = |b: Bytes| push_sse_event(job_bg, b);
    if line.is_empty() {
        acc.current_sse_event = None;
        return;
    }
    if let Some(ev_name) = line.strip_prefix("event:") {
        acc.current_sse_event = Some(ev_name.trim().to_ascii_lowercase());
        return;
    }
    if let Some(data_str) = line.strip_prefix("data:") {
        let trimmed = data_str.trim();
        if let Some(message) = sse_error(acc.current_sse_event.as_deref(), trimmed) {
            acc.stream_error = Some(StreamError::from_engine(message));
            return;
        }
        if trimmed == "[DONE]" {
            acc.saw_done_or_finish = true;
            return;
        }
        if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
            turn_telem.ingest_chunk(&v);
            if let Some(fr) = v
                .pointer("/choices/0/finish_reason")
                .and_then(|x| x.as_str())
                .filter(|s| !s.is_empty())
            {
                acc.saw_done_or_finish = true;
                acc.last_finish_reason = Some(fr.to_string());
            }
            let rc_opt = v
                .pointer("/choices/0/delta/reasoning_content")
                .or_else(|| v.pointer("/choices/0/delta/reasoning"))
                .and_then(|c| c.as_str())
                .filter(|s| !s.is_empty());
            let ct_opt = v
                .pointer("/choices/0/delta/content")
                .and_then(|c| c.as_str())
                .filter(|s| !s.is_empty());
            let tc_arr = v
                .pointer("/choices/0/delta/tool_calls")
                .and_then(|x| x.as_array());
            if rc_opt.is_some() || ct_opt.is_some() || tc_arr.is_some() {
            note_progress(acc, clock, turn_telem, rc_opt, ct_opt, tc_arr);
        }
            if let Some(rc) = rc_opt {
                push_bounded_str(sink.full_reasoning, rc, MAX_ACCUMULATED_TEXT_BYTES);
                let ev = json!({
                    "type": "agent_choice_reasoning",
                    "content": rc
                });
                push(Bytes::from(minus_core::sse_data(&ev)));
            }
            if let Some(delta) = ct_opt
            && take_content(acc, job_bg, sink, delta)
        {
            return;
        }
            if let Some(arr) = tc_arr {
            take_tool_deltas(acc, job_bg, round, arr);
        }
        }
    }
}

/// Canlı hız ve ilerleme ölçümünü günceller.
pub(super) fn note_progress(acc: &mut StreamAcc, clock: &RequestClock, turn_telem: &UsageTelemetry, rc_opt: Option<&str>, ct_opt: Option<&str>, tc_arr: Option<&Vec<Value>>) {
    let added_chars = rc_opt.map_or(0, |s| s.chars().count())
        + ct_opt.map_or(0, |s| s.chars().count())
        + tc_arr.map_or(0, |arr| {
            arr.iter()
                .filter_map(|t| t.pointer("/function/arguments").and_then(|a| a.as_str()))
                .map(|s| s.chars().count())
                .sum::<usize>()
        });
    acc.gen_chars = acc.gen_chars.saturating_add(added_chars);
    acc.gen_chunks = acc.gen_chunks.saturating_add(1);
    let new_tok_est = acc.gen_chunks.max(acc.gen_chars.div_ceil(4) as u64).max(1);
    acc.last_gen_tok_est = new_tok_est;

    let now_i = std::time::Instant::now();
    let mut lm = clock.state_bg.live_metrics.locked();
    if acc.first_tok_at.is_none() {
        acc.first_tok_at = Some(now_i);
        lm.phase = "writing".to_string();
        let p_ms = now_i.duration_since(clock.req_start).as_secs_f64() * 1000.0;
        lm.prompt_ms += p_ms;
        // Strata kendi gerçek promptTps değerini /api/monitor üzerinden verir;
        // burada uydurma (uncached / p_ms) bölmesi yapma.
        let use_strata = clock.cloud_provider.is_none()
            && clock.backend_base.contains(&format!(":{}", clock.state_bg.paths.strata_port));
        if !use_strata && p_ms >= 200.0 && clock.uncached_prompt_tok > 0 {
            let raw_p = (clock.uncached_prompt_tok as f64) / (p_ms / 1000.0);
            if raw_p > 0.0 && raw_p < 3000.0 {
                lm.prompt_tps = raw_p;
            }
        }
    }
    let first = *acc.first_tok_at.get_or_insert(now_i);
    let d_ms = now_i.duration_since(first).as_secs_f64() * 1000.0;
    let delta_ms = (d_ms - acc.last_decode_ms).max(0.0);
    acc.last_decode_ms = d_ms;
    lm.output_tokens = new_tok_est;
    if turn_telem.prompt_tokens > 0 {
        lm.prompt_tokens = turn_telem.prompt_tokens;
    }
    lm.decode_ms += delta_ms;
    if d_ms >= 350.0 {
        let raw_g = (new_tok_est as f64) / (d_ms / 1000.0);
        if raw_g < 1000.0 {
            lm.decode_tps = raw_g;
        }
    }
}

/// Yanıt metni parçasını düşünce ve yanıt olarak ayırıp yayınlar; metin döngüye girdiyse `true`.
pub(super) fn take_content(acc: &mut StreamAcc, job_bg: &Arc<StreamJob>, sink: &mut Sink, delta: &str) -> bool {
    let push = |b: Bytes| push_sse_event(job_bg, b);
    let (th_delta, ans_delta) = acc.think_splitter.push(delta);
    if !th_delta.is_empty() {
        push_bounded_str(sink.full_reasoning, &th_delta, MAX_ACCUMULATED_TEXT_BYTES);
        let ev = json!({
            "type": "agent_choice_reasoning",
            "content": th_delta
        });
        push(Bytes::from(minus_core::sse_data(&ev)));
    }
    push_bounded_str(&mut acc.round_text, &ans_delta, MAX_ACCUMULATED_TEXT_BYTES);
    let ans_delta = acc.tag_hold.push(&ans_delta);
    if !ans_delta.is_empty() {
        push_bounded_str(sink.full_text, &ans_delta, MAX_ACCUMULATED_TEXT_BYTES);
        let ev = json!({
            "type": "agent_choice",
            "content": ans_delta
        });
        push(Bytes::from(minus_core::sse_data(&ev)));
        for s in sink.sentence_buf.push(&ans_delta) {
            if let Err(loop_err) = sink.rep_guard.check_text_loop(&s) {
                sink.rep_guard.clear_text_lines();
                acc.text_loop_warning = Some(loop_err);
                break;
            }
            let ev_s = json!({
                "type": "tts_sentence",
                "sentence": s
            });
            push(Bytes::from(minus_core::sse_data(&ev_s)));
        }
        if acc.text_loop_warning.is_some() {
            return true;
        }
    }
    false
}

/// Parça parça gelen araç çağrılarını birleştirir.
pub(super) fn take_tool_deltas(acc: &mut StreamAcc, job_bg: &Arc<StreamJob>, round: usize, arr: &[Value]) {
    let push = |b: Bytes| push_sse_event(job_bg, b);
    for (arr_pos, item) in arr.iter().enumerate() {
        let id_opt = item.get("id").and_then(|x| x.as_str()).filter(|s| !s.is_empty());
        let idx = match item.get("index").and_then(|x| x.as_u64()) {
            Some(i) => i as usize,
            None => {
                if let Some(id) = id_opt {
                    acc.tc_acc
                        .iter()
                        .find(|(_, (eid, _, _))| eid == id)
                        .map(|(&k, _)| k)
                        .unwrap_or_else(|| acc.tc_acc.len())
                } else {
                    acc.tc_acc.keys().next_back().copied().unwrap_or(arr_pos)
                }
            }
        };
        if !acc.tc_acc.contains_key(&idx) && acc.tc_acc.len() >= MAX_TOOL_CALLS_PER_ROUND {
            continue;
        }
        let entry = acc.tc_acc.entry(idx).or_insert_with(|| (String::new(), String::new(), String::new()));
        if let Some(id) = id_opt {
            entry.0 = id.to_string();
        }
        let nm_delta = item.pointer("/function/name").and_then(|x| x.as_str()).filter(|s| !s.is_empty());
        if let Some(nm) = nm_delta
            && entry.1 != nm
        {
            push_bounded_str(&mut entry.1, nm, 256);
        }
        let ag_delta = item.pointer("/function/arguments").and_then(|x| x.as_str()).unwrap_or("");
        if !ag_delta.is_empty() {
            push_bounded_str(&mut entry.2, ag_delta, minus_core::limits::MAX_STREAM_TOOL_ARGS_BYTES);
        }
        if nm_delta.is_some() || !ag_delta.is_empty() {
            let partial_id = if entry.0.is_empty() {
                format!("call_{}_{}", round, idx)
            } else {
                entry.0.clone()
            };
            let ev_partial = json!({
                "type": "partial_tool_call",
                "tool_call": {
                    "id": partial_id,
                    "type": "function",
                    "function": {
                        "name": entry.1,
                        "arguments": ag_delta
                    }
                }
            });
            push(Bytes::from(minus_core::sse_data(&ev_partial)));
        }
    }
}

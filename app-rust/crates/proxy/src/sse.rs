//! Gerçek zamanlı SSE akış çeviricileri (thinking + text + tool_calls tam destekli):
//! - OpenAI SSE -> Anthropic Messages SSE (`message_start`, `content_block_delta`, `input_json_delta`, `message_stop`)
//! - OpenAI SSE -> OpenAI Responses API SSE (`response.created`, `response.output_text.delta`, `response.function_call_arguments.delta`, `response.completed`)

use minus_core::now_ms;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};

static SSE_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Default)]
pub struct AnthropicSseState {
    pub started: bool,
    pub finished: bool,
    pub model: String,
    pub msg_id: String,
    pub current_block: Option<&'static str>, // "thinking" | "text" | "tool_use"
    pub active_tool_idx: Option<usize>,
    pub block_index: usize,
    pub has_tool_use: bool,
    pub hit_max_tokens: bool,
    pub input_tokens: u64,
    pub cached_tokens: u64,
    pub output_tokens: u64,
    pub healed_tools: u32,
    pub tool_meta: BTreeMap<usize, (String, String)>, // tc_idx -> (id, name)
    pub tool_buffers: BTreeMap<usize, (String, String, String)>, // tc_idx -> (id, name, raw_args)
}

impl AnthropicSseState {
    pub fn new(model: String) -> Self {
        let seq = SSE_SEQ.fetch_add(1, Ordering::Relaxed);
        Self {
            model,
            msg_id: format!("msg_{}_{}", now_ms(), seq),
            ..Default::default()
        }
    }

    fn emit_event(event: &str, data: &Value) -> String {
        format!("event: {event}\ndata: {data}\n\n")
    }

    pub fn start_frame(&mut self) -> String {
        if self.started {
            return String::new();
        }
        self.started = true;
        Self::emit_event(
            "message_start",
            &json!({
                "type": "message_start",
                "message": {
                    "id": self.msg_id,
                    "type": "message",
                    "role": "assistant",
                    "content": [],
                    "model": self.model,
                    "stop_reason": Value::Null,
                    "usage": { "input_tokens": self.input_tokens, "output_tokens": 0 }
                }
            }),
        )
    }

    fn close_current_block(&mut self, out: &mut String) {
        if self.current_block.take().is_some() {
            out.push_str(&Self::emit_event(
                "content_block_stop",
                &json!({ "type": "content_block_stop", "index": self.block_index }),
            ));
            self.block_index += 1;
            self.active_tool_idx = None;
        }
    }

    fn switch_block(&mut self, kind: &'static str, out: &mut String) {
        if self.current_block == Some(kind) {
            return;
        }
        self.close_current_block(out);
        let block = match kind {
            "thinking" => json!({ "type": "thinking", "thinking": "" }),
            _ => json!({ "type": "text", "text": "" }),
        };
        out.push_str(&Self::emit_event(
            "content_block_start",
            &json!({ "type": "content_block_start", "index": self.block_index, "content_block": block }),
        ));
        self.current_block = Some(kind);
    }

    fn flush_buffered_tools(&mut self, out: &mut String) {
        if self.tool_buffers.is_empty() {
            return;
        }
        self.close_current_block(out);
        let pending = std::mem::take(&mut self.tool_buffers);
        for (_tc_idx, (id, name, raw_args)) in pending {
            let args_to_emit = if raw_args.trim().is_empty() {
                "{}".to_string()
            } else {
                match minus_agent::heal_tool_arguments(&raw_args) {
                    Ok((val, healed)) => {
                        if healed {
                            self.healed_tools += 1;
                        }
                        serde_json::to_string(&val).unwrap_or(raw_args)
                    }
                    Err(_) => raw_args,
                }
            };
            out.push_str(&Self::emit_event(
                "content_block_start",
                &json!({
                    "type": "content_block_start",
                    "index": self.block_index,
                    "content_block": { "type": "tool_use", "id": id, "name": name, "input": {} }
                }),
            ));
            out.push_str(&Self::emit_event(
                "content_block_delta",
                &json!({
                    "type": "content_block_delta",
                    "index": self.block_index,
                    "delta": { "type": "input_json_delta", "partial_json": args_to_emit }
                }),
            ));
            out.push_str(&Self::emit_event(
                "content_block_stop",
                &json!({ "type": "content_block_stop", "index": self.block_index }),
            ));
            self.block_index += 1;
        }
        self.active_tool_idx = None;
    }

    pub fn push_openai_chunk(&mut self, v: &Value) -> String {
        let mut out = self.start_frame();
        if let Some(u) = v.get("usage") {
            if let Some(p) = u.get("prompt_tokens").and_then(|x| x.as_u64()) {
                self.input_tokens = p;
            }
            if let Some(c) = u.get("completion_tokens").and_then(|x| x.as_u64()) {
                self.output_tokens = c;
            }
            if let Some(cached) = u.pointer("/prompt_tokens_details/cached_tokens").and_then(|x| x.as_u64()) {
                self.cached_tokens = cached;
            }
        }
        if v.pointer("/choices/0/finish_reason").and_then(|x| x.as_str()) == Some("length") {
            self.hit_max_tokens = true;
        }
        if let Some(rc) = v
            .pointer("/choices/0/delta/reasoning_content")
            .or_else(|| v.pointer("/choices/0/delta/reasoning"))
            .and_then(|x| x.as_str())
            .filter(|s| !s.is_empty())
        {
            self.switch_block("thinking", &mut out);
            out.push_str(&Self::emit_event(
                "content_block_delta",
                &json!({
                    "type": "content_block_delta",
                    "index": self.block_index,
                    "delta": { "type": "thinking_delta", "thinking": rc }
                }),
            ));
        }
        if let Some(ct) = v
            .pointer("/choices/0/delta/content")
            .and_then(|x| x.as_str())
            .filter(|s| !s.is_empty())
        {
            self.switch_block("text", &mut out);
            out.push_str(&Self::emit_event(
                "content_block_delta",
                &json!({
                    "type": "content_block_delta",
                    "index": self.block_index,
                    "delta": { "type": "text_delta", "text": ct }
                }),
            ));
        }
        if let Some(tcs) = v.pointer("/choices/0/delta/tool_calls").and_then(|x| x.as_array()) {
            const MAX_SSE_TOOL_ENTRIES: usize = 64;
            const MAX_SSE_TOOL_ARGS_BYTES: usize = 512 * 1024;
            for tc in tcs {
                let tc_idx = tc.get("index").and_then(|x| x.as_u64()).unwrap_or(0) as usize;
                if !self.tool_buffers.contains_key(&tc_idx) && self.tool_buffers.len() >= MAX_SSE_TOOL_ENTRIES {
                    continue;
                }
                let default_id = format!("toolu_{}_{}_{}", now_ms(), SSE_SEQ.fetch_add(1, Ordering::Relaxed), tc_idx);
                let meta = self
                    .tool_meta
                    .entry(tc_idx)
                    .or_insert_with(|| (default_id.clone(), String::new()));
                if let Some(id_in) = tc.get("id").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) {
                    meta.0 = id_in.to_string();
                }
                if let Some(nm_in) = tc.pointer("/function/name").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) {
                    if meta.1.is_empty() {
                        meta.1 = nm_in.to_string();
                    } else if meta.1 == nm_in {
                        // Tam ad tekrarlandıysa atla
                    } else if nm_in.starts_with(&meta.1) {
                        meta.1 = nm_in.to_string();
                    } else {
                        meta.1.push_str(nm_in);
                    }
                }
                let id = meta.0.clone();
                let name = meta.1.clone();
                let args_delta = tc.pointer("/function/arguments").and_then(|x| x.as_str()).unwrap_or("");

                self.close_current_block(&mut out);
                self.has_tool_use = true;
                let buf = self
                    .tool_buffers
                    .entry(tc_idx)
                    .or_insert_with(|| (id.clone(), name.clone(), String::new()));
                buf.0 = id;
                buf.1 = name;
                if !args_delta.is_empty() && buf.2.len() < MAX_SSE_TOOL_ARGS_BYTES {
                    let remain = MAX_SSE_TOOL_ARGS_BYTES - buf.2.len();
                    let mut take = remain.min(args_delta.len());
                    while take > 0 && !args_delta.is_char_boundary(take) {
                        take -= 1;
                    }
                    buf.2.push_str(&args_delta[..take]);
                }
            }
        }
        out
    }

    pub fn finish(&mut self) -> String {
        if self.finished {
            return String::new();
        }
        self.finished = true;
        let mut out = self.start_frame();
        self.close_current_block(&mut out);
        self.flush_buffered_tools(&mut out);
        let stop_reason = if self.hit_max_tokens {
            "max_tokens"
        } else if self.has_tool_use {
            "tool_use"
        } else {
            "end_turn"
        };
        let net_input_tokens = self.input_tokens.saturating_sub(self.cached_tokens);
        out.push_str(&Self::emit_event(
            "message_delta",
            &json!({
                "type": "message_delta",
                "delta": {
                    "stop_reason": stop_reason,
                    "stop_sequence": Value::Null
                },
                "usage": {
                    "input_tokens": net_input_tokens,
                    "output_tokens": self.output_tokens,
                    "cache_read_input_tokens": self.cached_tokens
                }
            }),
        ));
        out.push_str(&Self::emit_event("message_stop", &json!({ "type": "message_stop" })));
        out
    }
}

pub struct ResponsesSseState {
    pub started: bool,
    pub finished: bool,
    pub hit_max_tokens: bool,
    pub model: String,
    pub resp_id: String,
    pub item_id: String,
    pub full_text: String,
    pub input_tokens: u64,
    pub cached_tokens: u64,
    pub output_tokens: u64,
    pub healed_tools: u32,
    pub next_output_index: usize,
    pub message_output_index: Option<usize>,
    pub message_closed: bool,
    pub tool_output_indices: BTreeMap<usize, usize>,
    pub tool_calls: BTreeMap<usize, (String, String, String)>, // idx -> (call_id, name, args)
    pub emitted_tool_items: BTreeSet<usize>,
}

impl ResponsesSseState {
    pub fn new(model: String) -> Self {
        let ts = now_ms();
        let seq = SSE_SEQ.fetch_add(1, Ordering::Relaxed);
        Self {
            started: false,
            finished: false,
            hit_max_tokens: false,
            model,
            resp_id: format!("resp_{ts}_{seq}"),
            item_id: format!("msg_{ts}_{seq}"),
            full_text: String::new(),
            input_tokens: 0,
            cached_tokens: 0,
            output_tokens: 0,
            healed_tools: 0,
            next_output_index: 0,
            message_output_index: None,
            message_closed: false,
            tool_output_indices: BTreeMap::new(),
            tool_calls: BTreeMap::new(),
            emitted_tool_items: BTreeSet::new(),
        }
    }

    fn emit(event: &str, data: &Value) -> String {
        format!("event: {event}\ndata: {data}\n\n")
    }

    pub fn push_openai_chunk(&mut self, v: &Value) -> String {
        let mut out = String::new();
        if !self.started {
            self.started = true;
            out.push_str(&Self::emit(
                "response.created",
                &json!({
                    "type": "response.created",
                    "response": { "id": self.resp_id, "object": "response", "status": "in_progress", "model": self.model }
                }),
            ));
        }
        if let Some(u) = v.get("usage") {
            if let Some(p) = u.get("prompt_tokens").and_then(|x| x.as_u64()) {
                self.input_tokens = p;
            }
            if let Some(c) = u.get("completion_tokens").and_then(|x| x.as_u64()) {
                self.output_tokens = c;
            }
            if let Some(cached) = u.pointer("/prompt_tokens_details/cached_tokens").and_then(|x| x.as_u64()) {
                self.cached_tokens = cached;
            }
        }
        if v.pointer("/choices/0/finish_reason").and_then(|x| x.as_str()) == Some("length") {
            self.hit_max_tokens = true;
        }
        if let Some(rc) = v
            .pointer("/choices/0/delta/reasoning_content")
            .or_else(|| v.pointer("/choices/0/delta/reasoning"))
            .and_then(|x| x.as_str())
            .filter(|s| !s.is_empty())
        {
            out.push_str(&Self::emit(
                "response.reasoning_summary_text.delta",
                &json!({ "type": "response.reasoning_summary_text.delta", "delta": rc }),
            ));
        }
        if let Some(ct) = v
            .pointer("/choices/0/delta/content")
            .and_then(|x| x.as_str())
            .filter(|s| !s.is_empty())
        {
            let msg_out_idx = match self.message_output_index {
                Some(idx) => idx,
                None => {
                    let idx = self.next_output_index;
                    self.next_output_index += 1;
                    self.message_output_index = Some(idx);
                    out.push_str(&Self::emit(
                        "response.output_item.added",
                        &json!({
                            "type": "response.output_item.added",
                            "output_index": idx,
                            "item": {
                                "id": self.item_id,
                                "type": "message",
                                "role": "assistant",
                                "status": "in_progress",
                                "content": []
                            }
                        }),
                    ));
                    out.push_str(&Self::emit(
                        "response.content_part.added",
                        &json!({
                            "type": "response.content_part.added",
                            "item_id": self.item_id,
                            "output_index": idx,
                            "content_index": 0,
                            "part": { "type": "output_text", "text": "" }
                        }),
                    ));
                    idx
                }
            };
            self.full_text.push_str(ct);
            out.push_str(&Self::emit(
                "response.output_text.delta",
                &json!({
                    "type": "response.output_text.delta",
                    "item_id": self.item_id,
                    "output_index": msg_out_idx,
                    "content_index": 0,
                    "delta": ct
                }),
            ));
        }
        if let Some(tcs) = v.pointer("/choices/0/delta/tool_calls").and_then(|x| x.as_array()) {
            const MAX_SSE_TOOL_ENTRIES: usize = 64;
            const MAX_SSE_TOOL_ARGS_BYTES: usize = 512 * 1024;
            for tc in tcs {
                let idx = tc.get("index").and_then(|x| x.as_u64()).unwrap_or(0) as usize;
                if !self.tool_calls.contains_key(&idx) && self.tool_calls.len() >= MAX_SSE_TOOL_ENTRIES {
                    continue;
                }
                let out_idx = *self.tool_output_indices.entry(idx).or_insert_with(|| {
                    let next = self.next_output_index;
                    self.next_output_index += 1;
                    next
                });
                let entry = self.tool_calls.entry(idx).or_insert_with(|| {
                    (
                        format!("fc_{}_{}_{}", now_ms(), SSE_SEQ.fetch_add(1, Ordering::Relaxed), idx),
                        String::new(),
                        String::new(),
                    )
                });
                if let Some(id) = tc.get("id").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) {
                    entry.0 = id.to_string();
                }
                if let Some(nm) = tc.pointer("/function/name").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) {
                    if entry.1.is_empty() {
                        entry.1 = nm.to_string();
                    } else if entry.1 == nm {
                        // Tam ad tekrarlandıysa atla
                    } else if nm.starts_with(&entry.1) {
                        entry.1 = nm.to_string();
                    } else {
                        entry.1.push_str(nm);
                    }
                }
                let call_id = entry.0.clone();
                let name = entry.1.clone();
                if !name.is_empty() && self.emitted_tool_items.insert(idx) {
                    out.push_str(&Self::emit(
                        "response.output_item.added",
                        &json!({
                            "type": "response.output_item.added",
                            "output_index": out_idx,
                            "item": {
                                "id": call_id,
                                "type": "function_call",
                                "call_id": call_id,
                                "name": name,
                                "arguments": "",
                                "status": "in_progress"
                            }
                        }),
                    ));
                }
                if let Some(ag) = tc.pointer("/function/arguments").and_then(|x| x.as_str()).filter(|s| !s.is_empty())
                    && entry.2.len() < MAX_SSE_TOOL_ARGS_BYTES
                {
                    let remain = MAX_SSE_TOOL_ARGS_BYTES - entry.2.len();
                    let mut take = remain.min(ag.len());
                    while take > 0 && !ag.is_char_boundary(take) {
                        take -= 1;
                    }
                    let slice = &ag[..take];
                    entry.2.push_str(slice);
                    out.push_str(&Self::emit(
                        "response.function_call_arguments.delta",
                        &json!({
                            "type": "response.function_call_arguments.delta",
                            "item_id": call_id,
                            "output_index": out_idx,
                            "delta": slice
                        }),
                    ));
                }
            }
        }
        out
    }

    pub fn finish(&mut self) -> String {
        if self.finished {
            return String::new();
        }
        self.finished = true;
        let mut out = String::new();
        if !self.started {
            self.started = true;
            out.push_str(&Self::emit(
                "response.created",
                &json!({
                    "type": "response.created",
                    "response": { "id": self.resp_id, "object": "response", "status": "in_progress", "model": self.model }
                }),
            ));
        }
        let item_status = if self.hit_max_tokens { "incomplete" } else { "completed" };
        let mut indexed_items: Vec<(usize, Value)> = Vec::new();
        if let Some(msg_idx) = self.message_output_index
            && !self.message_closed
        {
            self.message_closed = true;
            out.push_str(&Self::emit(
                "response.output_text.done",
                &json!({
                    "type": "response.output_text.done",
                    "item_id": self.item_id,
                    "output_index": msg_idx,
                    "content_index": 0,
                    "text": self.full_text
                }),
            ));
            out.push_str(&Self::emit(
                "response.content_part.done",
                &json!({
                    "type": "response.content_part.done",
                    "item_id": self.item_id,
                    "output_index": msg_idx,
                    "content_index": 0,
                    "part": { "type": "output_text", "text": self.full_text }
                }),
            ));
            let msg_item = json!({
                "id": self.item_id,
                "type": "message",
                "role": "assistant",
                "status": item_status,
                "content": [{ "type": "output_text", "text": self.full_text }]
            });
            out.push_str(&Self::emit(
                "response.output_item.done",
                &json!({
                    "type": "response.output_item.done",
                    "output_index": msg_idx,
                    "item": msg_item
                }),
            ));
            indexed_items.push((msg_idx, msg_item));
        }
        for (&idx, (call_id, name, args)) in &self.tool_calls {
            let out_idx = *self.tool_output_indices.get(&idx).unwrap_or(&idx);
            let healed_args = match minus_agent::heal_tool_arguments(args) {
                Ok((val, healed)) => {
                    if healed {
                        self.healed_tools += 1;
                    }
                    serde_json::to_string(&val).unwrap_or_else(|_| args.clone())
                }
                Err(_) => args.clone(),
            };
            if self.emitted_tool_items.insert(idx) {
                out.push_str(&Self::emit(
                    "response.output_item.added",
                    &json!({
                        "type": "response.output_item.added",
                        "output_index": out_idx,
                        "item": {
                            "id": call_id,
                            "type": "function_call",
                            "call_id": call_id,
                            "name": name,
                            "arguments": "",
                            "status": "in_progress"
                        }
                    }),
                ));
            }
            out.push_str(&Self::emit(
                "response.function_call_arguments.done",
                &json!({
                    "type": "response.function_call_arguments.done",
                    "item_id": call_id,
                    "output_index": out_idx,
                    "arguments": healed_args
                }),
            ));
            let completed_item = json!({
                "id": call_id,
                "type": "function_call",
                "call_id": call_id,
                "name": name,
                "arguments": healed_args,
                "status": item_status
            });
            out.push_str(&Self::emit(
                "response.output_item.done",
                &json!({
                    "type": "response.output_item.done",
                    "output_index": out_idx,
                    "item": completed_item
                }),
            ));
            indexed_items.push((out_idx, completed_item));
        }
        indexed_items.sort_by_key(|(i, _)| *i);
        let output_items: Vec<Value> = indexed_items.into_iter().map(|(_, item)| item).collect();
        out.push_str(&Self::emit(
            "response.completed",
            &json!({
                "type": "response.completed",
                "response": {
                    "id": self.resp_id,
                    "object": "response",
                    "status": item_status,
                    "model": self.model,
                    "output": output_items,
                    "usage": {
                        "input_tokens": self.input_tokens,
                        "output_tokens": self.output_tokens,
                        "total_tokens": self.input_tokens + self.output_tokens,
                        "input_tokens_details": { "cached_tokens": self.cached_tokens }
                    }
                }
            }),
        ));
        out
    }
}

/// Bayt düzeyinde UTF-8 güvenli SSE satır çözücü (TCP paket sınırlarında çok baytlı karakterleri bozmaz).
#[derive(Default)]
pub struct SseLineDecoder {
    buf: Vec<u8>,
}

impl SseLineDecoder {
    pub fn new() -> Self {
        Self { buf: Vec::new() }
    }

    pub fn push(&mut self, bytes: &[u8]) -> Vec<String> {
        self.buf.extend_from_slice(bytes);
        let mut lines = Vec::new();
        let mut start = 0usize;
        for (i, &b) in self.buf.iter().enumerate() {
            if b == b'\n' {
                let mut slice = &self.buf[start..i];
                if slice.ends_with(b"\r") {
                    slice = &slice[..slice.len() - 1];
                }
                lines.push(String::from_utf8_lossy(slice).into_owned());
                start = i + 1;
            }
        }
        if start > 0 {
            self.buf.drain(..start);
        }
        lines
    }

    pub fn finish(&mut self) -> Option<String> {
        if self.buf.is_empty() {
            return None;
        }
        let mut raw = std::mem::take(&mut self.buf);
        if raw.ends_with(b"\r") {
            raw.pop();
        }
        Some(String::from_utf8_lossy(&raw).into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anthropic_and_responses_sse_translate_thinking_text_and_tool_calls() {
        let mut a = AnthropicSseState::new("qwen4".into());
        let s1 = a.push_openai_chunk(&json!({"choices":[{"delta":{"reasoning_content":"plan"}}],"usage":{"prompt_tokens":42,"completion_tokens":7}}));
        let s2 = a.push_openai_chunk(&json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c1","function":{"name":"read_file","arguments":"{'path':'a.rs',}"}}]}}]}));
        let s3 = a.finish();
        let all_a = format!("{s1}{s2}{s3}");
        assert!(s1.contains("thinking_delta"));
        assert!(all_a.contains("tool_use") && all_a.contains("input_json_delta"));
        assert!(all_a.contains("\\\"path\\\":\\\"a.rs\\\""), "Anthropic SSE bozuk JSON'u onarmalı");
        assert_eq!(a.healed_tools, 1);
        assert!(s3.contains("\"stop_reason\":\"tool_use\"") && s3.contains("message_stop"));
        assert!(s3.contains("\"input_tokens\":42"));
        assert!(a.finish().is_empty(), "ikinci finish() tekrar message_stop üretmemeli");

        let mut r = ResponsesSseState::new("qwen4".into());
        let r1 = r.push_openai_chunk(&json!({"choices":[{"delta":{"content":"bakıyorum"}}]}));
        let r2 = r.push_openai_chunk(&json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"fc1","function":{"name":"read_file","arguments":"{'path':"}}]}}]}));
        let r2b = r.push_openai_chunk(&json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"fc1","function":{"name":"read_file","arguments":"'a.rs',}"}}]}}]}));
        let r3 = r.finish();
        assert!(r1.contains("response.output_text.delta"));
        assert!(r2.contains("response.output_item.added") && r2.contains("response.function_call_arguments.delta"));
        assert!(r2b.contains("response.function_call_arguments.delta"));
        assert!(r3.contains("response.function_call_arguments.done") && r3.contains("response.output_item.done"));
        assert!(r3.contains("\"type\":\"function_call\"") && r3.contains("response.completed"));
        assert!(r3.contains("\"name\":\"read_file\"") && !r3.contains("read_fileread_file"));
        assert!(r3.contains("\\\"path\\\":\\\"a.rs\\\""));
        assert_eq!(r.healed_tools, 1);
        assert!(r.finish().is_empty(), "ResponsesSseState::finish() idempotent olmalı");

        // Interleaved tool_calls (idx 0 -> idx 1 -> idx 0) her araç için YALNIZCA 1 content_block_start üretmeli
        let mut inter = AnthropicSseState::new("qwen4".into());
        let _ = inter.push_openai_chunk(&json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c0","function":{"name":"read_file","arguments":"{"}}]}}]}));
        let _ = inter.push_openai_chunk(&json!({"choices":[{"delta":{"tool_calls":[{"index":1,"id":"c1","function":{"name":"search_files","arguments":"{\"q\":\"test\"}"}}]}}]}));
        let _ = inter.push_openai_chunk(&json!({"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"\"path\":\"a.rs\"}"}}]}}]}));
        let done = inter.finish();
        assert_eq!(done.matches("\"id\":\"c0\"").count(), 1, "c0 için çift content_block_start olmamalı");
        assert_eq!(done.matches("\"id\":\"c1\"").count(), 1, "c1 için çift content_block_start olmamalı");
        assert!(done.contains("\"name\":\"read_file\"") && done.contains("\"name\":\"search_files\""));
    }

    #[test]
    fn sse_repeated_letter_tool_names_tokens_and_responses_lifecycle() {
        // 1. Tekrarlı harf içeren araç adları ("a","d","d" -> "add", "add_a"+"l"+"l" -> "add_all")
        let mut a = AnthropicSseState::new("qwen4".into());
        for ch in ["a", "d", "d"] {
            let _ = a.push_openai_chunk(&json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c_add","function":{"name":ch}}]}}]}));
        }
        for ch in ["add_a", "l", "l"] {
            let _ = a.push_openai_chunk(&json!({"choices":[{"delta":{"tool_calls":[{"index":1,"id":"c_all","function":{"name":ch}}]}}]}));
        }
        let a_done = a.finish();
        assert!(a_done.contains("\"name\":\"add\""), "repeated letter 'd' lost: {a_done}");
        assert!(a_done.contains("\"name\":\"add_all\""), "repeated letter 'l' lost: {a_done}");

        // 2. Anthropic cached_tokens çift sayılmamalı ve length > tool_use önceliği korunmalı
        let mut a2 = AnthropicSseState::new("qwen4".into());
        let _ = a2.push_openai_chunk(&json!({
            "choices":[{"delta":{"tool_calls":[{"index":0,"id":"c0","function":{"name":"add","arguments":"{}"}}]},"finish_reason":"length"}],
            "usage":{"prompt_tokens":100,"completion_tokens":10,"prompt_tokens_details":{"cached_tokens":40}}
        }));
        let a2_done = a2.finish();
        assert!(a2_done.contains("\"input_tokens\":60"), "cached_tokens double-counted: {a2_done}");
        assert!(a2_done.contains("\"cache_read_input_tokens\":40"));
        assert!(a2_done.contains("\"stop_reason\":\"max_tokens\""), "length must override tool_use: {a2_done}");

        // Destructive: cached_tokens > prompt_tokens taşmamalı (saturating_sub)
        let mut a3 = AnthropicSseState::new("qwen4".into());
        let _ = a3.push_openai_chunk(&json!({
            "choices":[{"delta":{"content":"hi"}}],
            "usage":{"prompt_tokens":5,"completion_tokens":1,"prompt_tokens_details":{"cached_tokens":99}}
        }));
        let a3_done = a3.finish();
        assert!(a3_done.contains("\"input_tokens\":0"));

        // 3. ResponsesSseState: output_item.added, content_part.added, output_item.done, dinamik output_index, length -> incomplete
        let mut r = ResponsesSseState::new("qwen4".into());
        let r1 = r.push_openai_chunk(&json!({"choices":[{"delta":{"content":"merhaba"}}]}));
        let r2 = r.push_openai_chunk(&json!({
            "choices":[{"delta":{"tool_calls":[{"index":0,"id":"fc0","function":{"name":"a"}}]}}],
        }));
        let _ = r.push_openai_chunk(&json!({"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"name":"d"}}]}}]}));
        let _ = r.push_openai_chunk(&json!({"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"name":"d","arguments":"{}"}}]},"finish_reason":"length"}]}));
        let r3 = r.finish();
        assert!(r1.contains("response.output_item.added") && r1.contains("response.content_part.added"));
        assert!(r1.contains("\"output_index\":0"));
        assert!(r2.contains("\"output_index\":1"));
        assert!(r3.contains("response.output_item.done") && r3.contains("\"name\":\"add\""));
        assert!(r3.contains("\"status\":\"incomplete\""));

        // Tool-only ResponsesSseState: output_index 0'dan başlamalı (1 değil)
        let mut r_tool = ResponsesSseState::new("qwen4".into());
        let rt1 = r_tool.push_openai_chunk(&json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"fc_only","function":{"name":"ping","arguments":"{}"}}]}}]}));
        assert!(rt1.contains("\"output_index\":0"), "tool-only should start at output_index 0: {rt1}");
    }

    #[test]
    fn sse_line_decoder_reassembles_1_byte_split_turkish_utf8() {
        let mut dec = SseLineDecoder::new();
        let raw = "data: {\"text\":\"ğüşiöçİĞÜŞÖÇ\"}\r\n\n".as_bytes();
        let mut lines = Vec::new();
        for b in raw {
            lines.extend(dec.push(std::slice::from_ref(b)));
        }
        assert!(dec.finish().is_none());
        assert_eq!(lines, vec!["data: {\"text\":\"ğüşiöçİĞÜŞÖÇ\"}", ""]);
    }
}

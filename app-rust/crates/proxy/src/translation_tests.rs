//! İki protokolün çevirisi uçtan uca: istek gövdesi ve motor parçalarından üretilen olaylar.

use crate::{engine_stream::MAX_TOOL_ARGS_BYTES, images::MAX_PROXY_DATA_IMAGE_BYTES, *};
use serde_json::{json, Value};

fn no_documents(_: &str, _: &str) -> Option<String> {
    None
}

fn anthropic_to_openai_request(request: &Value, model: &str) -> Value {
    anthropic_to_chat(request, model, &no_documents).unwrap()
}

fn responses_to_chat_request(request: &Value, model: &str) -> Value {
    responses_to_chat(request, model, &no_documents).unwrap().0
}

fn openai_to_anthropic_response(response: &Value, model: &str) -> (Value, u32) {
    chat_to_anthropic(response, model, Vec::new())
}

fn chat_to_responses_output(response: &Value, model: &str) -> (Value, u32) {
    chat_to_responses(response, model, &json!({}), ToolMap::default(), Vec::new())
}

/// Motor parçalarını yazıcıya akış gibi verir.
struct Session<W: ReplyWriter> {
    engine: EngineStream,
    writer: W,
}

impl<W: ReplyWriter> Session<W> {
    fn new(writer: W) -> Self {
        Self { engine: EngineStream::new([]), writer }
    }

    fn push(&mut self, chunk: &Value) -> String {
        let deltas = self.engine.push(format!("data: {chunk}\n\n").as_bytes(), &mut |_| {}).unwrap();
        deltas.into_iter().map(|d| self.writer.delta(d)).collect()
    }

    /// Akış `[DONE]` ile biter.
    fn finish(&mut self) -> String {
        self.engine.push(b"data: [DONE]\n\n", &mut |_| {}).unwrap();
        self.stop()
    }

    /// Bağlantı kapandı.
    fn stop(&mut self) -> String {
        let (deltas, finish) = self.engine.end(&mut |_| {});
        let mut out: String = deltas.into_iter().map(|d| self.writer.delta(d)).collect();
        out += &self.writer.finish(&finish, self.engine.usage());
        out
    }
}

fn anthropic() -> Session<AnthropicReply> {
    Session::new(AnthropicReply::new("qwen4"))
}

fn responses() -> Session<ResponsesReply> {
    Session::new(ResponsesReply::new("qwen4", &json!({}), ToolMap::default()))
}

/// Olayları (ad, veri) olarak ayırır.
fn events(raw: &str) -> Vec<Value> {
    raw.lines().filter_map(|l| l.strip_prefix("data: ")).map(|d| serde_json::from_str(d).unwrap()).collect()
}

#[test]
fn anthropic_roundtrip_translates_system_tools_and_heals_broken_json() {
    let req = json!({
        "model": "qwen4",
        "system": "Sen Minus'sin.",
        "max_tokens": 1024,
        "messages": [{ "role": "user", "content": "Merhaba" }],
        "tools": [{ "name": "read_file", "description": "oku", "input_schema": { "type": "object" } }]
    });
    let oai = anthropic_to_openai_request(&req, "fallback");
    assert_eq!(oai["messages"][0]["role"], json!("system"));
    assert_eq!(oai["tools"][0]["function"]["name"], json!("read_file"));

    let fake_oai_resp = json!({
        "choices": [{
            "message": {
                "reasoning_content": "düşünüyorum",
                "content": "Tamam",
                "tool_calls": [{ "id": "c1", "function": { "name": "read_file", "arguments": "{'path': 'a.rs',}" } }]
            }
        }],
        "usage": { "prompt_tokens": 100, "completion_tokens": 20, "prompt_tokens_details": { "cached_tokens": 85 } }
    });
    let (anth, healed) = openai_to_anthropic_response(&fake_oai_resp, "qwen4");
    assert_eq!(healed, 1);
    assert_eq!(anth["stop_reason"], json!("tool_use"));
    assert_eq!(anth["usage"]["cache_read_input_tokens"], json!(85));
}

#[test]
fn responses_api_translates_codex_input_and_output() {
    let req = json!({
        "model": "qwen4",
        "instructions": "Kod yaz",
        "input": [{ "type": "message", "role": "user", "content": "Cargo.toml oku" }],
        "tools": [{ "type": "function", "name": "read_file", "parameters": { "type": "object" } }]
    });
    let chat = responses_to_chat_request(&req, "qwen4");
    assert_eq!(chat["messages"].as_array().unwrap().len(), 2);

    let fake_resp = json!({
        "choices": [{
            "message": {
                "reasoning_content": "plan",
                "content": "Okudum.",
                "tool_calls": [{ "id": "fc1", "function": { "name": "read_file", "arguments": "{\"path\":\"Cargo.toml\",}" } }]
            }
        }],
        "usage": { "prompt_tokens": 50, "completion_tokens": 10 }
    });
    let (out, healed) = chat_to_responses_output(&fake_resp, "qwen4");
    assert_eq!(healed, 1);
    assert_eq!(out["object"], json!("response"));
    assert_eq!(out["output"].as_array().unwrap().len(), 3);
}

#[test]
fn anthropic_tool_result_precedes_user_text_and_unwraps_content_array() {
    let req = json!({
        "model": "qwen4",
        "messages": [{
            "role": "user",
            "content": [
                { "type": "tool_result", "tool_use_id": "call_1", "content": [{ "type": "text", "text": "dosya icerigi" }] },
                { "type": "text", "text": "şimdi özetle" }
            ]
        }]
    });
    let oai = anthropic_to_openai_request(&req, "qwen4");
    let msgs = oai["messages"].as_array().unwrap();
    assert_eq!(msgs.len(), 2);
    assert_eq!(msgs[0]["role"], json!("tool"));
    assert_eq!(msgs[0]["content"], json!("dosya icerigi"));
    assert_eq!(msgs[1]["role"], json!("user"));
    assert_eq!(msgs[1]["content"], json!("şimdi özetle"));
}

#[test]
fn module16_proxy_regressions_images_max_tokens_and_grouped_function_calls() {
    // P0-2: Anthropic image + stop_sequences + finish_reason == "length" -> "max_tokens"
    let anth_req = json!({
        "model": "qwen4",
        "top_p": 0.9,
        "stop_sequences": ["STOP"],
        "messages": [{
            "role": "user",
            "content": [
                { "type": "text", "text": "Bu nedir?" },
                { "type": "image", "source": { "type": "base64", "media_type": "image/png", "data": "AAAA" } }
            ]
        }]
    });
    let oai = anthropic_to_openai_request(&anth_req, "qwen4");
    assert_eq!(oai["top_p"], json!(0.9));
    assert_eq!(oai["stop"], json!(["STOP"]));
    let parts = oai["messages"][0]["content"].as_array().unwrap();
    assert_eq!(parts.len(), 2);
    assert_eq!(parts[1]["type"], json!("image_url"));

    let len_resp = json!({
        "choices": [{ "finish_reason": "length", "message": { "content": "kesildi" } }],
        "usage": { "prompt_tokens": 10, "completion_tokens": 5 }
    });
    let (anth_out, _) = openai_to_anthropic_response(&len_resp, "qwen4");
    assert_eq!(anth_out["stop_reason"], json!("max_tokens"));

    // P0-2: Responses ardışık function_call tek assistant mesajında birleşmeli + dizi output çözülmeli
    let resp_req = json!({
        "model": "qwen4",
        "temperature": 0.2,
        "input": [
            { "type": "function_call", "call_id": "c1", "name": "read_file", "arguments": "{\"path\":\"a.rs\"}" },
            { "type": "function_call", "call_id": "c2", "name": "read_file", "arguments": "{\"path\":\"b.rs\"}" },
            { "type": "function_call_output", "call_id": "c1", "output": [{ "type": "input_text", "text": "icerik A" }] }
        ]
    });
    let chat = responses_to_chat_request(&resp_req, "qwen4");
    let cmsgs = chat["messages"].as_array().unwrap();
    assert_eq!(cmsgs.len(), 2, "ardışık function_call tek assistant mesajında birleşmeli");
    assert_eq!(cmsgs[0]["tool_calls"].as_array().unwrap().len(), 2);
    assert_eq!(cmsgs[1]["content"], json!("icerik A"));
    assert_eq!(chat["temperature"], json!(0.2));

    // P0-8: launcher satır sonu / komut enjeksiyonu ve port 0 reddedilmeli
    assert!(build_agent_launch_profile("codex", 8765, "qwen4\nRemove-Item C:\\", false, None).is_err());
    assert!(build_agent_launch_profile("codex", 0, "qwen4", false, None).is_err());

    // P2-1: Anthropic tool_choice, is_error ve SSRF image URL filtresi
    let bad_local_img = format!("{}:8080/secret.png", concat!("http", "://127.0.0.1"));
    let ok_img = format!("{}example.com/ok.png", concat!("https", "://"));
    let anth_tc = json!({
        "model": "qwen4",
        "tool_choice": { "type": "any" },
        "messages": [{
            "role": "user",
            "content": [
                { "type": "tool_result", "tool_use_id": "c1", "is_error": true, "content": "izin yok" },
                { "type": "image", "source": { "type": "url", "url": bad_local_img } },
                { "type": "image", "source": { "type": "url", "url": ok_img } }
            ]
        }]
    });
    let oai_tc = anthropic_to_openai_request(&anth_tc, "qwen4");
    assert_eq!(oai_tc["tool_choice"], json!("required"));
    assert_eq!(oai_tc["messages"][0]["content"], json!("[tool_error] izin yok"));
    let img_parts: Vec<&Value> = oai_tc["messages"][1]["content"].as_array().unwrap().iter().filter(|p| p["type"] == "image_url").collect();
    assert_eq!(img_parts.len(), 1, "loopback görsel URL elenmeli");
    assert_eq!(img_parts[0]["image_url"]["url"], json!(ok_img));

    // P2-2: Responses input_image, tool_choice ve cached_tokens
    let bad_file_img = concat!("file", ":///secret.png");
    let resp_mm = json!({
        "model": "qwen4",
        "tool_choice": { "type": "function", "name": "read_file" },
        "input": [{
            "type": "message",
            "role": "user",
            "content": [
                { "type": "input_text", "text": "ekrana bak" },
                { "type": "input_image", "image_url": "data:image/png;base64,AAAA" },
                { "type": "input_image", "image_url": bad_file_img }
            ]
        }]
    });
    let chat_mm = responses_to_chat_request(&resp_mm, "qwen4");
    assert_eq!(chat_mm["tool_choice"]["function"]["name"], json!("read_file"));
    let mm_parts = chat_mm["messages"][0]["content"].as_array().unwrap();
    assert_eq!(mm_parts.iter().filter(|p| p["type"] == "image_url").count(), 1, "file şeması elenmeli, data:image kalmalı");
    assert!(mm_parts.iter().any(|p| p["text"].as_str().is_some_and(|t| t.contains("Görsel alınmadı"))), "elenen görsel sessizce kaybolmamalı");
    let (resp_out, _) = chat_to_responses_output(&json!({
        "choices": [{ "message": { "content": "ok" } }],
        "usage": { "prompt_tokens": 100, "completion_tokens": 10, "prompt_tokens_details": { "cached_tokens": 75 } }
    }), "qwen4");
    assert_eq!(resp_out["usage"]["input_tokens_details"]["cached_tokens"], json!(75));
}

#[test]
fn p11_anthropic_preserves_thinking_document_tool_images_stream_options_and_caps_sse_buffers() {
    let req = json!({
        "model": "claude-sonnet",
        "stream": true,
        "messages": [
            {
                "role": "assistant",
                "content": [
                    { "type": "thinking", "thinking": "adim 1" },
                    { "type": "tool_use", "id": "tu_1", "name": "snap", "input": {} }
                ]
            },
            {
                "role": "user",
                "content": [
                    {
                        "type": "tool_result",
                        "tool_use_id": "tu_1",
                        "content": [
                            { "type": "text", "text": "ekran alindi" },
                            { "type": "image", "source": { "type": "base64", "media_type": "image/png", "data": "iVBORw0KGgo=" } }
                        ]
                    },
                    {
                        "type": "document",
                        "title": "not.txt",
                        "source": { "type": "text", "data": "belge icerigi" }
                    }
                ]
            }
        ]
    });
    let oa = anthropic_to_openai_request(&req, "default");
    assert_eq!(oa["stream_options"]["include_usage"], json!(true));
    let msgs = oa["messages"].as_array().unwrap();
    assert_eq!(msgs[0]["reasoning_content"], json!("adim 1"));
    assert_eq!(msgs[1]["role"], json!("tool"));
    assert!(msgs[1]["content"].as_str().unwrap().contains("ekran alindi"));
    let user_content = msgs[2]["content"].as_array().unwrap();
    assert!(user_content.iter().any(|p| p["type"] == json!("image_url")));
    assert!(user_content.iter().any(|p| p["text"].as_str().unwrap_or("").contains("belge icerigi")));

    // Atomik msg_ ID benzersizliği
    let sample_resp = json!({ "choices": [{ "message": { "content": "ok" } }] });
    let (r1, _) = openai_to_anthropic_response(&sample_resp, "m");
    let (r2, _) = openai_to_anthropic_response(&sample_resp, "m");
    assert_ne!(r1["id"], r2["id"]);

    // P11-3: bir çağrının argümanları 512 KiB ile sınırlı; sınırı aşan çağrı yarım hâliyle istemciye verilmez
    let big_chunk = "a".repeat(300 * 1024);
    const { assert!(MAX_TOOL_ARGS_BYTES <= 512 * 1024) };
    let big = json!({
        "choices": [{ "delta": { "tool_calls": [{ "index": 0, "id": "t0", "function": { "name": "f", "arguments": big_chunk } }] } }]
    });
    let mut anth_sse = anthropic();
    let mut resp_sse = responses();
    for _ in 0..3 {
        anth_sse.push(&big);
        resp_sse.push(&big);
    }
    for idx in 1..80usize {
        anth_sse.push(&json!({
            "choices": [{ "delta": { "tool_calls": [{ "index": idx, "id": format!("t{idx}"), "function": { "name": "f", "arguments": "{}" } }] } }]
        }));
    }
    anth_sse.finish();
    resp_sse.finish();
    assert_eq!(anth_sse.writer.tool_calls(), 63, "64 çağrı sınırı, biri aşırı büyük");
    assert_eq!(anth_sse.writer.message()["stop_reason"], json!("max_tokens"));
    assert_eq!(resp_sse.writer.tool_calls(), 0);
}

#[test]
fn anthropic_and_responses_converters_strip_ssrf_svg_and_oversized_base64() {
    let huge_b64 = "A".repeat(MAX_PROXY_DATA_IMAGE_BYTES + 16);
    let anth_req = json!({
        "model": "qwen4",
        "messages": [{
            "role": "user",
            "content": [
                { "type": "text", "text": "selam" },
                { "type": "image", "source": { "type": "url", "url": "http://10.0.0.1/a.png" } },
                { "type": "image", "source": { "type": "url", "url": "http://[::ffff:127.0.0.1]/b.png" } },
                { "type": "image", "source": { "type": "url", "url": "http://[64:ff9b::127.0.0.1]/c.png" } },
                { "type": "image", "source": { "type": "base64", "media_type": "image/svg+xml", "data": "PHN2Zz4=" } },
                { "type": "image", "source": { "type": "base64", "media_type": "image/png", "data": huge_b64 } },
                { "type": "image", "source": { "type": "url", "url": "https://example.com/ok.png" } }
            ]
        }]
    });
    let oai = anthropic_to_openai_request(&anth_req, "qwen4");
    let parts = oai["messages"][0]["content"].as_array().unwrap();
    let imgs: Vec<&str> = parts
        .iter()
        .filter_map(|p| p.pointer("/image_url/url").and_then(|v| v.as_str()))
        .collect();
    assert_eq!(imgs, vec!["https://example.com/ok.png"], "Yalnızca güvenli görsel kalmalı: {imgs:?}");

    let resp_req = json!({
        "model": "qwen4",
        "input": [{
            "type": "message",
            "role": "user",
            "content": [
                { "type": "input_text", "text": "kontrol" },
                { "type": "input_image", "image_url": "http://192.168.1.1/x.png" },
                { "type": "input_image", "image_url": "data:image/svg+xml;base64,PHN2Zz4=" },
                { "type": "input_image", "image_url": "https://example.com/good.png" }
            ]
        }]
    });
    let chat = responses_to_chat_request(&resp_req, "qwen4");
    let rparts = chat["messages"][0]["content"].as_array().unwrap();
    let rimgs: Vec<&str> = rparts
        .iter()
        .filter_map(|p| p.pointer("/image_url/url").and_then(|v| v.as_str()))
        .collect();
    assert_eq!(rimgs, vec!["https://example.com/good.png"], "Responses yalnızca güvenli görsel bırakmalı: {rimgs:?}");
}

#[test]
fn anthropic_tool_use_result_pairing_avoids_static_call_0_collision() {
    let req = json!({
        "model": "qwen4",
        "messages": [
            {
                "role": "assistant",
                "content": [
                    { "type": "tool_use", "name": "t1", "input": {} },
                    { "type": "tool_use", "id": "", "name": "t2", "input": {} }
                ]
            },
            {
                "role": "user",
                "content": [
                    { "type": "tool_result", "content": "res1" },
                    { "type": "tool_result", "tool_use_id": "", "content": "res2" }
                ]
            }
        ]
    });
    let oai = anthropic_to_openai_request(&req, "qwen4");
    let msgs = oai["messages"].as_array().unwrap();
    let tc = msgs[0]["tool_calls"].as_array().unwrap();
    let id1 = tc[0]["id"].as_str().unwrap();
    let id2 = tc[1]["id"].as_str().unwrap();
    assert_ne!(id1, "call_0");
    assert_ne!(id2, "call_0");
    assert_ne!(id1, id2);
    assert_eq!(msgs[1]["tool_call_id"].as_str().unwrap(), id1);
    assert_eq!(msgs[2]["tool_call_id"].as_str().unwrap(), id2);
}

#[test]
fn responses_call_ids_use_monotonic_counter_and_pair_outputs() {
    let req = json!({
        "model": "qwen4",
        "input": [
            { "type": "function_call", "name": "a", "arguments": "{}" },
            { "type": "function_call", "call_id": "", "name": "b", "arguments": "{}" },
            { "type": "function_call_output", "output": "ok_a" },
            { "type": "function_call_output", "call_id": "", "output": "ok_b" }
        ]
    });
    let chat = responses_to_chat_request(&req, "qwen4");
    let msgs = chat["messages"].as_array().unwrap();
    let tcs = msgs[0]["tool_calls"].as_array().unwrap();
    let id1 = tcs[0]["id"].as_str().unwrap();
    let id2 = tcs[1]["id"].as_str().unwrap();
    assert_ne!(id1, "call_0");
    assert_ne!(id2, "call_0");
    assert_ne!(id1, id2);
    assert_eq!(msgs[1]["tool_call_id"].as_str().unwrap(), id1);
    assert_eq!(msgs[2]["tool_call_id"].as_str().unwrap(), id2);
}

#[test]
fn p11_responses_preserves_object_arguments_finish_reason_stream_options_and_unique_ids() {
    let req = json!({
        "model": "qwen4",
        "stream": true,
        "input": [
            { "type": "function_call", "call_id": "c1", "name": "read", "arguments": { "path": "a.rs" } },
            {
                "type": "function_call_output",
                "call_id": "c1",
                "output": [
                    { "type": "input_text", "text": "ok" },
                    { "type": "input_image", "image_url": "data:image/png;base64,iVBORw0KGgo=" }
                ]
            }
        ]
    });
    let chat = responses_to_chat_request(&req, "qwen4");
    assert_eq!(chat["stream_options"]["include_usage"], json!(true));
    let args_s = chat["messages"][0]["tool_calls"][0]["function"]["arguments"].as_str().unwrap();
    assert!(args_s.contains("a.rs"), "nesne arguments korunmalı: {args_s}");
    assert_eq!(chat["messages"].as_array().unwrap().len(), 3, "görsel mesajı eklenmeli");

    let chat_resp = json!({
        "choices": [{
            "finish_reason": "length",
            "message": {
                "content": "kesildi",
                "tool_calls": [{
                    "function": { "name": "write", "arguments": { "k": "v" } }
                }]
            }
        }]
    });
    let (r1, _) = chat_to_responses_output(&chat_resp, "qwen4");
    let (r2, _) = chat_to_responses_output(&chat_resp, "qwen4");
    assert_eq!(r1["status"], json!("incomplete"));
    assert_eq!(r1["incomplete_details"]["reason"], json!("max_output_tokens"));
    assert_ne!(r1["id"], r2["id"], "ardışık yanıt ID'leri çakışmamalı");
    let fc_args = r1["output"][1]["arguments"].as_str().unwrap();
    assert!(fc_args.contains("\"k\":\"v\""), "nesne arguments korunmalı: {fc_args}");
}

#[test]
fn anthropic_and_responses_sse_translate_thinking_text_and_tool_calls() {
    let mut a = anthropic();
    let s1 = a.push(&json!({"choices":[{"delta":{"reasoning_content":"plan"}}],"usage":{"prompt_tokens":42,"completion_tokens":7}}));
    let s2 = a.push(&json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c1","function":{"name":"read_file","arguments":"{'path':'a.rs',}"}}]}}]}));
    let s3 = a.finish();
    let all_a = format!("{s1}{s2}{s3}");
    assert!(s1.contains("thinking_delta"));
    assert!(all_a.contains("tool_use") && all_a.contains("input_json_delta"));
    assert!(all_a.contains("\\\"path\\\":\\\"a.rs\\\""), "Anthropic SSE bozuk JSON'u onarmalı");
    assert_eq!(a.writer.healed(), 1);
    assert!(s3.contains("\"stop_reason\":\"tool_use\"") && s3.contains("message_stop"));
    assert!(s3.contains("\"input_tokens\":42"));
    assert!(a.finish().is_empty(), "ikinci finish() tekrar message_stop üretmemeli");

    let mut r = responses();
    let r1 = r.push(&json!({"choices":[{"delta":{"content":"bakıyorum"}}]}));
    let r2 = r.push(&json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"fc1","function":{"name":"read_file","arguments":"{'path':"}}]}}]}));
    let r2b = r.push(&json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"fc1","function":{"name":"read_file","arguments":"'a.rs',}"}}]}}]}));
    let r3 = format!("{r2b}{}", r.finish());
    assert!(r1.contains("response.output_text.delta"));
    assert!(r2.contains("response.output_item.added") && r2.contains("response.function_call_arguments.delta"));
    assert!(r2b.contains("response.function_call_arguments.delta"));
    assert!(r3.contains("response.function_call_arguments.done") && r3.contains("response.output_item.done"));
    assert!(r3.contains("\"type\":\"function_call\"") && r3.contains("response.completed"));
    assert!(r3.contains("\"name\":\"read_file\"") && !r3.contains("read_fileread_file"));
    assert!(r3.contains("\\\"path\\\":\\\"a.rs\\\""));
    assert_eq!(r.writer.healed(), 1);
    assert!(r.finish().is_empty(), "finish() idempotent olmalı");

    // Interleaved tool_calls (idx 0 -> idx 1 -> idx 0) her araç için YALNIZCA 1 content_block_start üretmeli
    let mut inter = anthropic();
    let mut done = String::new();
    done += &inter.push(&json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c0","function":{"name":"read_file","arguments":"{"}}]}}]}));
    done += &inter.push(&json!({"choices":[{"delta":{"tool_calls":[{"index":1,"id":"c1","function":{"name":"search_files","arguments":"{\"q\":\"test\"}"}}]}}]}));
    done += &inter.push(&json!({"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"\"path\":\"a.rs\"}"}}]}}]}));
    done += &inter.finish();
    assert_eq!(done.matches("\"id\":\"c0\"").count(), 1, "c0 için çift content_block_start olmamalı");
    assert_eq!(done.matches("\"id\":\"c1\"").count(), 1, "c1 için çift content_block_start olmamalı");
    assert!(done.contains("\"name\":\"read_file\"") && done.contains("\"name\":\"search_files\""));
}

#[test]
fn sse_repeated_letter_tool_names_tokens_and_responses_lifecycle() {
    // 1. Tekrarlı harf içeren araç adları ("a","d","d" -> "add", "add_a"+"l"+"l" -> "add_all")
    let mut a = anthropic();
    for ch in ["a", "d", "d"] {
        let _ = a.push(&json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c_add","function":{"name":ch}}]}}]}));
    }
    for ch in ["add_a", "l", "l"] {
        let _ = a.push(&json!({"choices":[{"delta":{"tool_calls":[{"index":1,"id":"c_all","function":{"name":ch}}]}}]}));
    }
    let a_done = a.finish();
    assert!(a_done.contains("\"name\":\"add\""), "repeated letter 'd' lost: {a_done}");
    assert!(a_done.contains("\"name\":\"add_all\""), "repeated letter 'l' lost: {a_done}");

    // 2. Anthropic cached_tokens çift sayılmamalı ve length > tool_use önceliği korunmalı
    let mut a2 = anthropic();
    let _ = a2.push(&json!({
        "choices":[{"delta":{"tool_calls":[{"index":0,"id":"c0","function":{"name":"add","arguments":"{}"}}]},"finish_reason":"length"}],
        "usage":{"prompt_tokens":100,"completion_tokens":10,"prompt_tokens_details":{"cached_tokens":40}}
    }));
    let a2_done = a2.finish();
    assert!(a2_done.contains("\"input_tokens\":60"), "cached_tokens double-counted: {a2_done}");
    assert!(a2_done.contains("\"cache_read_input_tokens\":40"));
    assert!(a2_done.contains("\"stop_reason\":\"max_tokens\""), "length must override tool_use: {a2_done}");

    // Destructive: cached_tokens > prompt_tokens taşmamalı (saturating_sub)
    let mut a3 = anthropic();
    let _ = a3.push(&json!({
        "choices":[{"delta":{"content":"hi"}}],
        "usage":{"prompt_tokens":5,"completion_tokens":1,"prompt_tokens_details":{"cached_tokens":99}}
    }));
    let a3_done = a3.finish();
    assert!(a3_done.contains("\"input_tokens\":0"));

    // 3. Responses: output_item.added, content_part.added, output_item.done, dinamik output_index, length -> incomplete
    let mut r = responses();
    let r1 = r.push(&json!({"choices":[{"delta":{"content":"merhaba"}}]}));
    let r2 = r.push(&json!({
        "choices":[{"delta":{"tool_calls":[{"index":0,"id":"fc0","function":{"name":"a"}}]}}],
    }));
    let _ = r.push(&json!({"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"name":"d"}}]}}]}));
    let r2c = r.push(&json!({"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"name":"d","arguments":"{}"}}]},"finish_reason":"length"}]}));
    let r3 = format!("{r2c}{}", r.finish());
    assert!(r1.contains("response.output_item.added") && r1.contains("response.content_part.added"));
    assert!(r1.contains("\"output_index\":0"));
    assert!(r2.contains("\"output_index\":1"));
    assert!(r3.contains("response.output_item.done") && r3.contains("\"name\":\"add\""));
    assert!(r3.contains("\"status\":\"incomplete\""));

    // Yalnızca araç: output_index 0'dan başlamalı (1 değil)
    let mut r_tool = responses();
    let rt1 = r_tool.push(&json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"fc_only","function":{"name":"ping","arguments":"{}"}}]}}]}));
    assert!(rt1.contains("\"output_index\":0"), "tool-only should start at output_index 0: {rt1}");
}


/// Akış olaylarını istemcinin yaptığı gibi birleştirir; akışsız yanıtla aynı ileti çıkmalıdır.
fn assemble_anthropic(raw: &str) -> Value {
    let mut message = Value::Null;
    let mut open: Option<usize> = None;
    for event in events(raw) {
        match event["type"].as_str().unwrap() {
            "message_start" => message = event["message"].clone(),
            "content_block_start" => {
                assert!(open.is_none(), "bloklar iç içe geçemez");
                let index = event["index"].as_u64().unwrap() as usize;
                assert_eq!(index, message["content"].as_array().unwrap().len());
                message["content"].as_array_mut().unwrap().push(event["content_block"].clone());
                open = Some(index);
            }
            "content_block_delta" => {
                let index = event["index"].as_u64().unwrap() as usize;
                assert_eq!(open, Some(index));
                let (block, delta) = (&mut message["content"][index], &event["delta"]);
                match delta["type"].as_str().unwrap() {
                    "text_delta" => block["text"] = json!(format!("{}{}", block["text"].as_str().unwrap(), delta["text"].as_str().unwrap())),
                    "thinking_delta" => block["thinking"] = json!(format!("{}{}", block["thinking"].as_str().unwrap(), delta["thinking"].as_str().unwrap())),
                    "signature_delta" => block["signature"] = delta["signature"].clone(),
                    "input_json_delta" => block["input"] = serde_json::from_str(delta["partial_json"].as_str().unwrap()).unwrap(),
                    other => panic!("{other}"),
                }
            }
            "content_block_stop" => assert_eq!(open.take(), Some(event["index"].as_u64().unwrap() as usize)),
            "message_delta" => {
                message["stop_reason"] = event["delta"]["stop_reason"].clone();
                message["stop_sequence"] = event["delta"]["stop_sequence"].clone();
                message["usage"] = event["usage"].clone();
            }
            "message_stop" => assert!(open.is_none()),
            other => panic!("{other}"),
        }
    }
    message
}

fn mixed_reply() -> Vec<Value> {
    vec![
        json!({ "choices": [{ "delta": { "reasoning_content": "önce " } }] }),
        json!({ "choices": [{ "delta": { "reasoning_content": "bak" } }] }),
        json!({ "choices": [{ "delta": { "content": "İki dosyayı " } }] }),
        json!({ "choices": [{ "delta": { "content": "okuyorum." } }] }),
        json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 0, "id": "c0", "function": { "name": "read", "arguments": "" } }] } }] }),
        json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 0, "function": { "arguments": "{\"path\":" } }] } }] }),
        json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 0, "function": { "arguments": "\"a.rs\"}" } }] } }] }),
        json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 1, "id": "c1", "function": { "name": "read", "arguments": "{\"path\":\"b.rs\"}" } }] } }] }),
        json!({ "choices": [{ "delta": {}, "finish_reason": "tool_calls" }], "usage": { "prompt_tokens": 90, "completion_tokens": 12, "prompt_tokens_details": { "cached_tokens": 80 } } }),
    ]
}

#[test]
fn streamed_and_whole_anthropic_replies_are_the_same_message() {
    let mut session = anthropic();
    let mut raw: String = mixed_reply().iter().map(|c| session.push(c)).collect();
    raw += &session.finish();
    let message = assemble_anthropic(&raw);
    assert_eq!(message, session.writer.message());
    let kinds: Vec<&str> = message["content"].as_array().unwrap().iter().map(|b| b["type"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["thinking", "text", "tool_use", "tool_use"]);
    assert_eq!(message["content"][2]["input"], json!({ "path": "a.rs" }));
    assert!(!message["content"][0]["signature"].as_str().unwrap().is_empty(), "imzasız düşünce bloğunu istemci geri göndermez");
    assert_eq!(message["usage"]["input_tokens"], 10);
}

#[test]
fn a_finished_tool_call_is_sent_before_the_reply_ends() {
    let chunks = mixed_reply();
    let mut session = anthropic();
    let sent: Vec<String> = chunks.iter().map(|c| session.push(c)).collect();
    assert!(!sent[5].contains("tool_use"));
    assert!(sent[6].contains("\"id\":\"c0\"") && sent[6].contains("content_block_stop"), "argümanı kapanan çağrı bekletilmemeli");
}

#[test]
fn a_call_cut_by_the_token_limit_is_never_run() {
    let cut = [
        json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 0, "id": "c0", "function": { "name": "write", "arguments": "{\"path\":\"a.rs\",\"content\":\"yarım" } }] } }] }),
        json!({ "choices": [{ "delta": {}, "finish_reason": "length" }] }),
    ];
    let mut session = anthropic();
    let mut raw: String = cut.iter().map(|c| session.push(c)).collect();
    raw += &session.finish();
    let message = assemble_anthropic(&raw);
    assert_eq!(message["stop_reason"], "max_tokens");
    assert!(message["content"].as_array().unwrap().iter().all(|b| b["type"] != "tool_use"), "{message}");
    assert!(message["content"][0]["text"].as_str().unwrap().contains("write"));

    let mut session = responses();
    let mut raw: String = cut.iter().map(|c| session.push(c)).collect();
    raw += &session.finish();
    let all = events(&raw);
    assert!(all.iter().all(|e| e["type"] != "response.output_item.done"), "Codex çağrıyı bu olayla çalıştırır");
    let last = all.last().unwrap();
    assert_eq!(last["type"], "response.incomplete");
    assert_eq!(last["response"]["output"], json!([]));
}

#[test]
fn a_broken_stream_ends_with_an_error_not_a_success() {
    let chunk = json!({ "choices": [{ "delta": { "content": "yarım" } }] });
    let mut session = anthropic();
    session.push(&chunk);
    let end = session.stop();
    assert!(end.contains("event: error") && !end.contains("message_stop"), "{end}");

    let mut session = responses();
    session.push(&chunk);
    let end = events(&session.stop());
    let last = end.last().unwrap();
    assert_eq!(last["type"], "response.failed");
    assert_eq!(last["response"]["error"]["code"], "server_error");
    assert!(end.iter().all(|e| e["type"] != "response.completed"));
}

#[test]
fn responses_events_are_numbered_and_match_the_final_response() {
    let mut session = responses();
    let mut raw: String = mixed_reply().iter().map(|c| session.push(c)).collect();
    raw += &session.finish();
    let all = events(&raw);
    for (number, event) in all.iter().enumerate() {
        assert_eq!(event["sequence_number"], number, "{event}");
    }
    assert_eq!((all[0]["type"].as_str(), all[1]["type"].as_str()), (Some("response.created"), Some("response.in_progress")));
    let done: Vec<&Value> = all.iter().filter(|e| e["type"] == "response.output_item.done").map(|e| &e["item"]).collect();
    let response = &all.last().unwrap()["response"];
    assert_eq!(json!(done), response["output"]);
    assert_eq!(response["output"][0]["summary"][0]["text"], "önce bak");
    assert_eq!(response["output"][1]["content"][0]["text"], "İki dosyayı okuyorum.");
    assert_eq!(response["output"][2]["arguments"], "{\"path\":\"a.rs\"}");
    assert_eq!(response["usage"]["total_tokens"], 102);
    let text: String = all.iter().filter(|e| e["type"] == "response.function_call_arguments.delta" && e["output_index"] == 2).map(|e| e["delta"].as_str().unwrap()).collect();
    assert_eq!(text, "{\"path\":\"a.rs\"}");
}

#[test]
fn codex_freeform_and_namespaced_tools_come_back_in_their_own_shape() {
    let request = json!({
        "input": [
            { "type": "message", "role": "developer", "content": [{ "type": "input_text", "text": "kurallar" }] },
            { "type": "message", "role": "user", "content": [{ "type": "input_text", "text": "yama uygula" }] },
            { "type": "reasoning", "summary": [{ "type": "summary_text", "text": "plan" }], "encrypted_content": null },
            { "type": "custom_tool_call", "call_id": "p0", "name": "apply_patch", "input": "*** Begin Patch" },
            { "type": "custom_tool_call_output", "call_id": "p0", "output": "tamam" }
        ],
        "tools": [
            { "type": "custom", "name": "apply_patch", "description": "yama", "format": { "type": "grammar", "syntax": "lark", "definition": "start: patch" } },
            { "type": "namespace", "name": "mcp__files", "description": "", "tools": [{ "type": "function", "name": "read", "parameters": { "type": "object" } }] },
            { "type": "web_search" }
        ]
    });
    let (body, map) = responses_to_chat(&request, "qwen4", &no_documents).unwrap();
    assert_eq!(offered_tools(&body), ["apply_patch", "mcp__files__read"]);
    assert!(body["tools"][0]["function"]["description"].as_str().unwrap().contains("start: patch"));
    let messages = body["messages"].as_array().unwrap();
    assert_eq!(messages[0], json!({ "role": "system", "content": "kurallar" }));
    assert_eq!(messages[2]["reasoning_content"], "plan");
    assert_eq!(messages[2]["tool_calls"][0]["function"]["arguments"], "{\"input\":\"*** Begin Patch\"}");
    assert_eq!(messages[3], json!({ "role": "tool", "tool_call_id": "p0", "content": "tamam" }));

    let mut session = Session::new(ResponsesReply::new("qwen4", &request, map));
    let mut raw = session.push(&json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 0, "id": "c0", "function": { "name": "apply_patch", "arguments": "{\"input\":\"*** Begin\\nPatch\"}" } }] } }] }));
    raw += &session.push(&json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 1, "id": "c1", "function": { "name": "mcp__files__read", "arguments": "{}" } }] }, "finish_reason": "tool_calls" }] }));
    raw += &session.finish();
    let output = events(&raw).last().unwrap()["response"]["output"].clone();
    assert_eq!((&output[0]["type"], &output[0]["name"], &output[0]["input"]), (&json!("custom_tool_call"), &json!("apply_patch"), &json!("*** Begin\nPatch")));
    assert_eq!((&output[1]["namespace"], &output[1]["name"]), (&json!("mcp__files"), &json!("read")));
}

#[test]
fn requests_that_cannot_be_honoured_are_refused_clearly() {
    let stored = responses_to_chat(&json!({ "previous_response_id": "resp_1", "input": "devam" }), "m", &no_documents).unwrap_err();
    assert!(stored.status == 400 && stored.message.contains("previous_response_id"));
    assert!(responses_to_chat(&json!({ "input": "x", "tool_choice": { "type": "web_search" } }), "m", &no_documents).is_err());
    assert!(anthropic_to_chat(&json!({ "model": "m" }), "m", &no_documents).is_err());
    let web_only = json!({ "messages": [{ "role": "user", "content": "ara" }], "tools": [{ "type": "web_search_20250305", "name": "web_search" }] });
    assert!(anthropic_to_chat(&web_only, "m", &no_documents).unwrap_err().message.contains("web_search"));
}

#[test]
fn claude_code_request_keeps_the_engine_cache_and_thinking_settings() {
    let request = |hash: &str| json!({
        "model": "qwen4", "max_tokens": 32000.0,
        "system": [{ "type": "text", "text": format!("x-anthropic-billing-header: cch={hash};") }, { "type": "text", "text": "Sen bir yardımcısın." }],
        "thinking": { "type": "enabled", "budget_tokens": 10000 },
        "tool_choice": { "type": "auto", "disable_parallel_tool_use": true },
        "tools": [
            { "name": "Read", "description": "oku", "input_schema": { "type": "object" } },
            { "type": "web_search_20250305", "name": "web_search" },
            { "type": "bash_20250124", "name": "bash" }
        ],
        "messages": [
            { "role": "user", "content": [{ "type": "document", "title": "a.pdf", "source": { "type": "base64", "media_type": "application/pdf", "data": "JVBERi0=" } }] },
            { "role": "assistant", "content": "{" }
        ]
    });
    let (first, second) = (anthropic_to_openai_request(&request("aa11"), "m"), anthropic_to_openai_request(&request("bb22"), "m"));
    assert_eq!(first, second, "her istekte değişen satır önbelleği düşürür");
    assert_eq!(first["messages"][0]["content"], "Sen bir yardımcısın.");
    assert_eq!(first["max_tokens"], 32000);
    assert_eq!(first["chat_template_kwargs"]["reasoning_effort"], "medium");
    assert_eq!(first["parallel_tool_calls"], false);
    assert_eq!(offered_tools(&first), ["Read", "bash"]);
    assert!(first["tools"][1]["function"]["parameters"]["properties"]["command"].is_object());
    let document = first["messages"][1]["content"].as_str().unwrap();
    assert!(document.contains("a.pdf") && !document.contains("JVBERi0="), "ham base64 modele dökülmemeli: {document}");
    assert_eq!(first["continue_final_message"], true, "yarım bırakılan yanıt sürdürülmeli");
    let read = |media: &str, _: &str| Some(format!("{media} metni"));
    assert!(anthropic_to_chat(&request("x"), "m", &read).unwrap()["messages"][1]["content"].as_str().unwrap().contains("application/pdf metni"));
}

#[test]
fn a_tool_call_written_inside_text_reaches_the_client_as_a_call() {
    let written = json!({ "choices": [{ "message": { "content": "Bakıyorum.\n<tool_call>{\"name\":\"read\",\"arguments\":{\"path\":\"a.rs\"}}</tool_call>" }, "finish_reason": "stop" }] });
    let (message, _) = chat_to_anthropic(&written, "m", vec!["read".into()]);
    assert_eq!(message["stop_reason"], "tool_use");
    assert_eq!(message["content"][1]["input"], json!({ "path": "a.rs" }));
    let (plain, _) = chat_to_anthropic(&written, "m", vec!["write".into()]);
    assert_eq!(plain["stop_reason"], "end_turn", "sunulmamış araç metin olarak kalır");
}

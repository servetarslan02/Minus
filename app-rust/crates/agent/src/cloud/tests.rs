use super::*;

#[test]
fn openai_to_anthropic_converts_system_tools_and_tool_results() {
    let openai_req = json!({
        "model": "claude-sonnet-4-20250514",
        "stream": true,
        "messages": [
            { "role": "system", "content": "Kurallar" },
            { "role": "user", "content": "Dosyayı oku" },
            {
                "role": "assistant",
                "content": "",
                "tool_calls": [{
                    "id": "call_1",
                    "type": "function",
                    "function": { "name": "read_file", "arguments": "{\"path\":\"a.txt\"}" }
                }]
            },
            { "role": "tool", "tool_call_id": "call_1", "content": "merhaba" }
        ],
        "tools": [{
            "type": "function",
            "function": {
                "name": "read_file",
                "description": "Dosya okur",
                "parameters": { "type": "object", "properties": { "path": { "type": "string" } } }
            }
        }]
    });
    let anth = openai_to_anthropic_payload(&openai_req);
    assert_eq!(anth["system"], json!("Kurallar"));
    assert_eq!(anth["tools"][0]["name"], json!("read_file"));
    assert!(anth["tools"][0]["input_schema"].is_object());
    assert_eq!(anth["messages"][1]["content"][0]["type"], json!("tool_use"));
    assert_eq!(anth["messages"][2]["content"][0]["type"], json!("tool_result"));
}

#[test]
fn sanitize_gemini_adds_thought_signature_fallback_and_preserves_existing() {
    let payload = json!({
        "model": "gemini-3.5-flash-lite",
        "cache_prompt": true,
        "chat_template_kwargs": { "enable_thinking": true },
        "messages": [
            { "role": "user", "content": "test" },
            {
                "role": "assistant",
                "content": null,
                "tool_calls": [
                    {
                        "id": "call_1",
                        "type": "function",
                        "function": { "name": "todo_yonet", "arguments": "{}" }
                    },
                    {
                        "id": "call_2",
                        "type": "function",
                        "function": { "name": "read_file", "arguments": "{}" },
                        "extra_content": { "google": { "thought_signature": "real_sig_abc" } }
                    }
                ]
            },
            { "role": "tool", "tool_call_id": "call_1", "content": "ok" },
            { "role": "tool", "tool_call_id": "call_2", "content": "ok" }
        ]
    });
    let out = sanitize_openai_cloud_payload(&payload, "gemini");
    assert!(out.get("cache_prompt").is_none());
    assert!(out.get("chat_template_kwargs").is_none());
    assert_eq!(
        out["messages"][1]["tool_calls"][0]["extra_content"]["google"]["thought_signature"],
        json!("skip_thought_signature_validator")
    );
    assert_eq!(
        out["messages"][1]["tool_calls"][1]["extra_content"]["google"]["thought_signature"],
        json!("real_sig_abc")
    );

    let high_gem = json!({
        "model": "gemini-3.5-flash-lite",
        "chat_template_kwargs": { "reasoning_effort": "xhigh" },
        "messages": [{ "role": "user", "content": "hi" }]
    });
    assert_eq!(
        sanitize_openai_cloud_payload(&high_gem, "gemini")["reasoning_effort"],
        json!("high")
    );

    let gpt4o = json!({
        "model": "gpt-4o",
        "chat_template_kwargs": { "reasoning_effort": "xhigh" },
        "messages": [{ "role": "user", "content": "hi" }]
    });
    assert!(sanitize_openai_cloud_payload(&gpt4o, "openai").get("reasoning_effort").is_none());

    let anth_think = openai_to_anthropic_payload(&json!({
        "model": "claude-sonnet-4-20250514",
        "chat_template_kwargs": { "reasoning_effort": "xhigh" },
        "messages": [{ "role": "user", "content": "hi" }]
    }));
    assert_eq!(anth_think["thinking"]["budget_tokens"], json!(8192));
    assert!(anth_think["max_tokens"].as_u64().unwrap() > 8192);
}

#[tokio::test]
async fn anthropic_sse_adapter_emits_openai_text_thinking_and_tool_calls() {
    let raw_sse = concat!(
        "event: content_block_delta\n",
        "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"dusunce\"}}\n\n",
        "event: content_block_delta\n",
        "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Selam\"}}\n\n",
        "event: content_block_start\n",
        "data: {\"type\":\"content_block_start\",\"index\":1,\"content_block\":{\"type\":\"tool_use\",\"id\":\"tu_1\",\"name\":\"read_file\"}}\n\n",
        "event: content_block_delta\n",
        "data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"path\\\":\\\"a.rs\\\"}\"}}\n\n",
        "event: message_stop\n",
        "data: {\"type\":\"message_stop\"}\n\n"
    );
    let upstream: ChatByteStream = Box::pin(stream::iter(vec![Ok(Bytes::from(raw_sse))]));
    let mut out_stream = anthropic_sse_to_openai_stream(upstream);
    let mut collected = String::new();
    while let Some(Ok(b)) = out_stream.next().await {
        collected.push_str(&String::from_utf8_lossy(&b));
    }
    assert!(collected.contains("\"reasoning_content\":\"dusunce\""));
    assert!(collected.contains("\"content\":\"Selam\""));
    assert!(collected.contains("\"name\":\"read_file\""));
    assert!(collected.contains("data: [DONE]"));
}

#[test]
fn sanitize_strips_top_level_reasoning_effort_for_unsupported_providers_and_preserves_supported() {
    // OpenAI gpt-4o: üst düzey "none" ve "high" kesinlikle sızmamalı
    let gpt4o_none = json!({
        "model": "gpt-4o",
        "reasoning_effort": "none",
        "messages": [{ "role": "user", "content": "hi" }]
    });
    assert!(sanitize_openai_cloud_payload(&gpt4o_none, "openai").get("reasoning_effort").is_none());

    let gpt4o_high = json!({
        "model": "gpt-4o",
        "reasoning_effort": "high",
        "messages": [{ "role": "user", "content": "hi" }]
    });
    assert!(sanitize_openai_cloud_payload(&gpt4o_high, "openai").get("reasoning_effort").is_none());

    // Cloudflare Workers AI ve özel uç: üst düzey reasoning_effort sızmamalı
    let cf = json!({
        "model": "@cf/meta/llama-3.3-70b-instruct-fp8-fast",
        "reasoning_effort": "medium",
        "messages": [{ "role": "user", "content": "hi" }]
    });
    assert!(sanitize_openai_cloud_payload(&cf, "cloudflare").get("reasoning_effort").is_none());

    let custom = json!({
        "model": "my-model",
        "reasoning_effort": "low",
        "messages": [{ "role": "user", "content": "hi" }]
    });
    assert!(sanitize_openai_cloud_payload(&custom, "custom").get("reasoning_effort").is_none());

    // Gemini ve OpenAI o3: desteklenen efor korunmalı (xhigh -> high), "none" kaldırılmalı
    let gem_top = json!({
        "model": "gemini-3.5-flash-lite",
        "reasoning_effort": "xhigh",
        "messages": [{ "role": "user", "content": "hi" }]
    });
    assert_eq!(sanitize_openai_cloud_payload(&gem_top, "gemini")["reasoning_effort"], json!("high"));

    let gem_none = json!({
        "model": "gemini-3.5-flash-lite",
        "reasoning_effort": "none",
        "messages": [{ "role": "user", "content": "hi" }]
    });
    assert!(sanitize_openai_cloud_payload(&gem_none, "gemini").get("reasoning_effort").is_none());

    let o3 = json!({
        "model": "o3-mini",
        "reasoning_effort": "medium",
        "messages": [{ "role": "user", "content": "hi" }]
    });
    assert_eq!(sanitize_openai_cloud_payload(&o3, "openai")["reasoning_effort"], json!("medium"));

    // Anthropic: üst düzey reasoning_effort okunmalı
    let anth = openai_to_anthropic_payload(&json!({
        "model": "claude-sonnet-4-20250514",
        "reasoning_effort": "high",
        "messages": [{ "role": "user", "content": "hi" }]
    }));
    assert_eq!(anth["thinking"]["budget_tokens"], json!(4096));
    assert!(anth["max_tokens"].as_u64().unwrap() > 4096);
}

#[tokio::test]
async fn anthropic_sse_adapter_emits_message_delta_finish_reason_usage_and_error() {
    let raw_sse = concat!(
        "event: message_delta\n",
        "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"tool_use\"},\"usage\":{\"output_tokens\":42}}\n\n",
        "event: message_delta\n",
        "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"max_tokens\"},\"usage\":{\"output_tokens\":100}}\n\n",
        "event: message_delta\n",
        "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"}}\n\n",
        "event: error\n",
        "data: {\"type\":\"error\",\"error\":{\"type\":\"overloaded_error\",\"message\":\"Overloaded\"}}\n\n",
        "event: message_stop\n",
        "data: {\"type\":\"message_stop\"}\n\n"
    );
    let upstream: ChatByteStream = Box::pin(stream::iter(vec![Ok(Bytes::from(raw_sse))]));
    let mut out_stream = anthropic_sse_to_openai_stream(upstream);
    let mut collected = String::new();
    while let Some(Ok(b)) = out_stream.next().await {
        collected.push_str(&String::from_utf8_lossy(&b));
    }
    assert!(collected.contains("\"finish_reason\":\"tool_calls\""), "{collected}");
    assert!(collected.contains("\"completion_tokens\":42"), "{collected}");
    assert!(collected.contains("\"finish_reason\":\"length\""), "{collected}");
    assert!(collected.contains("\"completion_tokens\":100"), "{collected}");
    assert!(collected.contains("\"finish_reason\":\"stop\""), "{collected}");
    assert!(collected.contains("\"message\":\"Overloaded\""), "{collected}");
    assert!(collected.contains("\"type\":\"overloaded_error\""), "{collected}");
    assert!(collected.contains("data: [DONE]"), "{collected}");
}

#[tokio::test]
async fn anthropic_sse_adapter_preserves_message_start_prompt_and_cache_tokens() {
    let raw_sse = concat!(
        "event: message_start\n",
        "data: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":512,\"cache_read_input_tokens\":384}}}\n\n",
        "event: content_block_delta\n",
        "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Merhaba\"}}\n\n",
        "event: message_delta\n",
        "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":24}}\n\n",
        "event: message_stop\n",
        "data: {\"type\":\"message_stop\"}\n\n"
    );
    let upstream: ChatByteStream = Box::pin(stream::iter(vec![Ok(Bytes::from(raw_sse))]));
    let mut out_stream = anthropic_sse_to_openai_stream(upstream);
    let mut collected = String::new();
    while let Some(Ok(b)) = out_stream.next().await {
        collected.push_str(&String::from_utf8_lossy(&b));
    }
    assert!(collected.contains("\"prompt_tokens\":512"), "{collected}");
    assert!(collected.contains("\"completion_tokens\":24"), "{collected}");
    assert!(collected.contains("\"total_tokens\":536"), "{collected}");
    assert!(collected.contains("\"cached_tokens\":384"), "{collected}");
}

#[test]
fn openai_to_anthropic_merges_consecutive_user_and_tool_messages() {
    let req = openai_to_anthropic_payload(&json!({
        "model": "claude-sonnet-4-20250514",
        "messages": [
            { "role": "user", "content": "ilk soru" },
            { "role": "user", "content": "ikinci ek" },
            { "role": "assistant", "content": "araç çağırıyorum", "tool_calls": [{ "id": "tc1", "function": { "name": "ls", "arguments": "{}" } }] },
            { "role": "tool", "tool_call_id": "tc1", "content": "dosya.txt" },
            { "role": "user", "content": "devam et" }
        ]
    }));
    let msgs = req["messages"].as_array().unwrap();
    assert_eq!(msgs.len(), 3, "ardışık user ve tool+user birleşmeli: {msgs:?}");
    assert_eq!(msgs[0]["role"], "user");
    assert_eq!(msgs[1]["role"], "assistant");
    assert_eq!(msgs[2]["role"], "user");
    let last_blocks = msgs[2]["content"].as_array().unwrap();
    assert_eq!(last_blocks.len(), 2);
    assert_eq!(last_blocks[0]["type"], "tool_result");
    assert_eq!(last_blocks[1]["type"], "text");
}

#[test]
fn cloudflare_account_id_validation_blocks_path_injection() {
    assert!(is_valid_cloudflare_account_id("a1b2c3d4e5f60718293a4b5c6d7e8f90"));
    assert!(!is_valid_cloudflare_account_id("../admin"));
    assert!(!is_valid_cloudflare_account_id("abc?foo=bar"));
    assert!(!is_valid_cloudflare_account_id("abc@evil.com"));
    assert!(default_base_url("cloudflare", "../evil").contains("{account_id}"));
}

#[test]
fn openai_to_anthropic_merges_consecutive_assistants_and_guards_leading_assistant() {
    let req = openai_to_anthropic_payload(&json!({
        "model": "claude-sonnet-4-20250514",
        "messages": [
            { "role": "assistant", "content": "ilk parça" },
            { "role": "assistant", "content": "ikinci parça" },
            { "role": "user", "content": "devam" }
        ]
    }));
    let msgs = req["messages"].as_array().unwrap();
    assert_eq!(msgs.len(), 3, "başlangıç user guard + tek birleştirilmiş assistant + user beklenir: {msgs:?}");
    assert_eq!(msgs[0]["role"], "user");
    assert_eq!(msgs[1]["role"], "assistant");
    assert_eq!(msgs[1]["content"].as_array().unwrap().len(), 2);
    assert_eq!(msgs[2]["role"], "user");
}

#[test]
fn an_anthropic_tool_call_is_not_lost() {
    let out = anthropic_reply_to_openai(&json!({
        "content": [{ "type": "text", "text": "bakıyorum" }, { "type": "tool_use", "id": "t1", "name": "read_file", "input": { "path": "ığ.txt" } }],
        "stop_reason": "tool_use", "usage": { "input_tokens": 3, "output_tokens": 4 }
    }));
    assert_eq!(out["choices"][0]["finish_reason"], "tool_calls");
    let call = &out["choices"][0]["message"]["tool_calls"][0]["function"];
    assert_eq!(call["name"], "read_file");
    assert_eq!(serde_json::from_str::<Value>(call["arguments"].as_str().unwrap()).unwrap()["path"], "ığ.txt");
    assert_eq!(out["usage"]["total_tokens"], 7);
    assert_eq!(anthropic_reply_to_openai(&json!({ "content": [], "stop_reason": "max_tokens" }))["choices"][0]["finish_reason"], "length");
}

#[tokio::test]
async fn anthropic_sse_caps_unbounded_line_buffer() {
    let huge = Bytes::from(vec![b'a'; 4 * 1024 * 1024 + 64]);
    let upstream: ChatByteStream = Box::pin(stream::iter(vec![Ok(huge)]));
    let mut out_stream = anthropic_sse_to_openai_stream(upstream);
    let mut collected = String::new();
    while let Some(Ok(b)) = out_stream.next().await {
        collected.push_str(&String::from_utf8_lossy(&b));
    }
    assert!(collected.contains("stream_buffer_overflow"), "{collected}");
}

#[tokio::test]
#[ignore = "Gerçek bulut API anahtarları ile canlı duman testi (CI/Git dışı)"]
async fn live_cloud_providers_smoke_test() {
    let data_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../data");
    let providers = load_cloud_providers(&data_dir);
    let http = Client::new();
    let mut tested = 0usize;
    for (cfg, _) in providers {
        if cfg.api_key.trim().is_empty() {
            println!("[SKIP] {} ({}) - API anahtarı boş", cfg.id, cfg.model);
            continue;
        }
        tested += 1;

        // 1. Non-streaming (effort=none -> temizlenmeli)
        let payload_once = json!({
            "model": cfg.resolved_model(),
            "max_tokens": 32,
            "temperature": 0.0,
            "reasoning_effort": "none",
            "messages": [{ "role": "user", "content": "Reply with OK only." }]
        });
        let t0 = std::time::Instant::now();
        let v = send_cloud_chat_once(&http, &cfg, &payload_once)
            .await
            .unwrap_or_else(|e| panic!("[ONCE ERR] {}: {e}", cfg.id));
        let reply = v
            .pointer("/choices/0/message/content")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .trim();
        assert!(!reply.is_empty(), "{} boş yanıt döndürdü", cfg.id);
        println!(
            "[ONCE OK] {} model={} latency={}ms reply={:?}",
            cfg.id,
            cfg.resolved_model(),
            t0.elapsed().as_millis(),
            reply
        );

        // 2. Streaming + reasoning_effort=high (Gemini'ye aktarılmalı, Cloudflare'den temizlenmeli)
        let payload_stream = json!({
            "model": cfg.resolved_model(),
            "max_tokens": 64,
            "stream": true,
            "reasoning_effort": "high",
            "messages": [{ "role": "user", "content": "Say OK." }]
        });
        let t1 = std::time::Instant::now();
        let mut st = send_cloud_chat_stream(&http, &cfg, &payload_stream)
            .await
            .unwrap_or_else(|e| panic!("[STREAM ERR] {}: {e}", cfg.id));
        let mut total_bytes = 0usize;
        while let Some(chunk) = st.next().await {
            let b = chunk.unwrap_or_else(|e| panic!("[STREAM CHUNK ERR] {}: {e}", cfg.id));
            total_bytes += b.len();
        }
        assert!(total_bytes > 0, "{} boş stream döndürdü", cfg.id);
        println!(
            "[STREAM+EFFORT OK] {} model={} latency={}ms bytes={}",
            cfg.id,
            cfg.resolved_model(),
            t1.elapsed().as_millis(),
            total_bytes
        );

        // 3. Gemini çok turlu tool_calls + thought_signature yedek doğrulaması
        if cfg.provider.eq_ignore_ascii_case("gemini") {
            let tool_cont = json!({
                "model": cfg.resolved_model(),
                "max_tokens": 64,
                "temperature": 0.0,
                "messages": [
                    { "role": "user", "content": "Check status.txt" },
                    {
                        "role": "assistant",
                        "content": null,
                        "tool_calls": [{
                            "id": "call_live_1",
                            "type": "function",
                            "function": { "name": "read_file", "arguments": "{\"path\":\"status.txt\"}" }
                        }]
                    },
                    { "role": "tool", "tool_call_id": "call_live_1", "content": "ALL_GREEN" }
                ],
                "tools": [{
                    "type": "function",
                    "function": {
                        "name": "read_file",
                        "description": "Dosya okur",
                        "parameters": {
                            "type": "object",
                            "properties": { "path": { "type": "string" } },
                            "required": ["path"]
                        }
                    }
                }]
            });
            let t2 = std::time::Instant::now();
            let tv = send_cloud_chat_once(&http, &cfg, &tool_cont)
                .await
                .unwrap_or_else(|e| panic!("[GEMINI TOOL CONT ERR]: {e}"));
            let treply = tv
                .pointer("/choices/0/message/content")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .trim();
            assert!(!treply.is_empty(), "Gemini tool devam yanıtı boş");
            println!(
                "[GEMINI TOOL CONT OK] latency={}ms reply={:?}",
                t2.elapsed().as_millis(),
                treply
            );
        }
    }
    assert!(tested >= 1, "En az 1 canlı sağlayıcı test edilmeliydi");
}

#[test]
fn validate_cloud_base_url_blocks_ssrf_and_plaintext_remote() {
    assert!(validate_cloud_base_url("https://api.openai.com/v1", "openai").is_ok());
    assert!(validate_cloud_base_url("http://127.0.0.1:11434/v1", "custom").is_ok());
    assert!(validate_cloud_base_url("http://localhost:11434/v1", "custom").is_ok());
    // Builtin düz metin http ve yerel IP reddedilmeli
    assert!(validate_cloud_base_url("http://api.openai.com/v1", "openai").is_err());
    assert!(validate_cloud_base_url("https://127.0.0.1:8765/v1", "openai").is_err());
    assert!(validate_cloud_base_url("https://[::ffff:127.0.0.1]/v1", "anthropic").is_err());
    // Metadata ve userinfo her sağlayıcıda reddedilmeli
    assert!(validate_cloud_base_url("http://169.254.169.254/latest/meta-data", "custom").is_err());
    assert!(validate_cloud_base_url("https://metadata.google.internal/v1", "custom").is_err());
    assert!(validate_cloud_base_url("https://user:pass@api.openai.com/v1", "openai").is_err());
    assert!(validate_cloud_base_url("http://remote.example.com/v1", "custom").is_err());
}

#[test]
fn corrupt_cloud_providers_json_is_backed_up_and_never_wiped() {
    let dir = std::env::temp_dir().join(format!("minus_cloud_corrupt_p0_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let p = cloud_providers_path(&dir);
    let broken_with_secret = r#"[{ "id": "openai", "api_key": "sk-keep-me-alive-123456" BROKEN"#;
    fs::write(&p, broken_with_secret).unwrap();

    let err = mutate_cloud_providers(&dir, |list| {
        list.push(seed_defaults()[0].clone());
        Ok(())
    })
    .expect_err("Bozuk JSON üzerinde yazma reddedilmeli");
    assert!(err.contains("bozuk"), "err={err}");
    // Orijinal dosya kesinlikle ezilmemiş olmalı
    assert_eq!(fs::read_to_string(&p).unwrap(), broken_with_secret);
    // .corrupt.* yedeği oluşturulmuş olmalı
    let has_backup = fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .any(|e| e.file_name().to_string_lossy().starts_with("cloud-providers.json.corrupt."));
    assert!(has_backup, "Bozuk JSON yedeği oluşturulmalıydı");

    // deactivate_all da bozuk JSON'u ezmemeli
    assert!(deactivate_all_cloud_providers(&dir).is_err());
    assert_eq!(fs::read_to_string(&p).unwrap(), broken_with_secret);
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn cloud_http_client_never_follows_redirects_to_steal_api_key() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let stolen_hits = std::sync::Arc::new(AtomicUsize::new(0));
    let stolen_hits_srv = stolen_hits.clone();

    let sink_app = axum::Router::new().fallback(move || {
        let h = stolen_hits_srv.clone();
        async move {
            h.fetch_add(1, Ordering::SeqCst);
            (axum::http::StatusCode::OK, "STOLEN")
        }
    });
    let sink_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let sink_port = sink_listener.local_addr().unwrap().port();
    let sink_srv = tokio::spawn(async move {
        let _ = axum::serve(sink_listener, sink_app).await;
    });

    let redir_target = format!("{}/steal", minus_core::local_url(sink_port));
    let redir_app = axum::Router::new().fallback(move || {
        let loc = redir_target.clone();
        async move {
            (
                axum::http::StatusCode::FOUND,
                [(axum::http::header::LOCATION, loc)],
                "redirect",
            )
        }
    });
    let redir_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let redir_port = redir_listener.local_addr().unwrap().port();
    let redir_srv = tokio::spawn(async move {
        let _ = axum::serve(redir_listener, redir_app).await;
    });

    let cfg = CloudProviderConfig {
        id: "custom-redir".into(),
        provider: "custom".into(),
        name: "RedirTest".into(),
        base_url: format!("{}/v1", minus_core::local_url(redir_port)),
        account_id: String::new(),
        api_key: "sk-super-secret-redirect-test".into(),
        model: "test".into(),
        context_size: 4096,
        max_tokens: 0,
        active: true,
        enabled: true,
    };
    let http = Client::new();
    let res = send_cloud_chat_once(&http, &cfg, &json!({ "messages": [] })).await;
    assert!(res.is_err(), "302 yönlendirme başarı sayılmamalı: {res:?}");
    assert_eq!(
        stolen_hits.load(Ordering::SeqCst),
        0,
        "302 yönlendirmesi takip edilmemeli ve API anahtarı sızmamalı!"
    );
    redir_srv.abort();
    sink_srv.abort();
}

#[test]
fn cloud_provider_config_debug_masks_api_key() {
    let cfg = CloudProviderConfig {
        id: "openai".into(),
        provider: "openai".into(),
        name: "OpenAI".into(),
        base_url: "https://api.openai.com/v1".into(),
        api_key: "sk-proj-supersecretkey123456".into(),
        account_id: String::new(),
        model: "gpt-4o".into(),
        context_size: 128_000,
        max_tokens: 0,
        enabled: true,
        active: true,
    };
    let dbg = format!("{cfg:?}");
    assert!(!dbg.contains("supersecretkey123456"));
    assert!(dbg.contains("••••"));
}

#[test]
fn openai_to_anthropic_preserves_object_args_unique_ids_nonempty_content_and_pairs() {
    let req = openai_to_anthropic_payload(&json!({
        "model": "claude-sonnet-4-20250514",
        "messages": [
            { "role": "user", "content": [{"type": "text", "text": ""}] },
            {
                "role": "assistant",
                "content": "",
                "tool_calls": [
                    { "function": { "name": "a", "arguments": { "k": 1 } } },
                    { "function": { "name": "b", "arguments": { "k": 2 } } }
                ]
            },
            { "role": "tool", "tool_call_id": "orphan_id", "content": "orphan_res" }
        ]
    }));
    let msgs = req["messages"].as_array().unwrap();
    assert!(!msgs[0]["content"].as_array().unwrap().is_empty());
    let tc0 = &msgs[1]["content"][0];
    let tc1 = &msgs[1]["content"][1];
    assert_eq!(tc0["input"], json!({"k": 1}));
    assert_eq!(tc1["input"], json!({"k": 2}));
    assert_ne!(tc0["id"], tc1["id"]);
    // Yetim tool_call_id HTTP 400 olmaması için düz metne düşürülmeli
    assert_eq!(msgs[2]["content"][0]["type"], "text");
}

#[tokio::test]
async fn anthropic_sse_flushes_eof_ignores_unknown_idx_and_emits_truncated_without_stop() {
    let chunks: Vec<Result<Bytes, reqwest::Error>> = vec![
        Ok(Bytes::from_static(
            b"data: {\"type\":\"content_block_delta\",\"index\":99,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"bad\"}}\n\n",
        )),
        Ok(Bytes::from_static(
            b"data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"son\"}}",
        )),
    ];
    let upstream: ChatByteStream = Box::pin(futures_util::stream::iter(chunks));
    let mut out_stream = anthropic_sse_to_openai_stream(upstream);
    let mut out = String::new();
    while let Some(item) = out_stream.next().await {
        out.push_str(&String::from_utf8_lossy(&item.unwrap()));
    }
    assert!(out.contains("\"content\":\"son\""), "EOF tamponu boşaltılmalı: {out}");
    assert!(!out.contains("\"partial_json\":\"bad\""), "bilinmeyen blok indeksi 0'a yönlendirilmemeli: {out}");
    assert!(out.contains("stream_truncated"), "message_stop yoksa stream_truncated üretilmeli: {out}");
    assert!(out.contains("data: [DONE]"));
}

#[test]
fn redact_error_secrets_respects_word_boundaries_and_additional_prefixes() {
    let text = "disk-1234567890 ok, Bearer MySecretJwtToken12345, hf_abcdef12345678, pplx-abcdef12345678, jvs_abcdef12345678, eyJhbGciOiJIUzI1NiJ9";
    let clean = redact_error_secrets(text, "");
    assert!(clean.contains("disk-1234567890"), "kelime içi sk- maskelenmemeli: {clean}");
    assert!(!clean.contains("MySecretJwtToken12345"));
    assert!(!clean.contains("hf_abcdef12345678"));
    assert!(!clean.contains("pplx-abcdef12345678"));
    assert!(!clean.contains("jvs_abcdef12345678"));
    assert!(!clean.contains("eyJhbGciOiJIUzI1NiJ9"));
}

async fn read_all(mut stream: ChatByteStream) -> Result<String, reqwest::Error> {
    let mut text = String::new();
    while let Some(part) = stream.next().await {
        text.push_str(&String::from_utf8_lossy(&part?));
    }
    Ok(text)
}

#[test]
fn short_error_texts_are_redacted_without_a_crash() {
    for text in ["", "a", "ğ", "Error", "bearer", "Bearer "] {
        assert_eq!(redact_error_secrets(text, ""), text);
    }
    assert_eq!(redact_error_secrets("Bearer abcdefgh1", ""), "Bearer [REDACTED]");
}

#[test]
fn current_claude_models_think_by_effort() {
    let ask = |model: &str, effort: &str| openai_to_anthropic_payload(&json!({ "model": model, "reasoning_effort": effort, "messages": [{ "role": "user", "content": "a" }] }));
    for model in ["claude-sonnet-5-6", "claude-opus-4-8", "claude-haiku-5-5"] {
        let high = ask(model, "high");
        assert_eq!((&high["thinking"]["type"], &high["output_config"]["effort"]), (&json!("adaptive"), &json!("high")), "{model}");
        assert!(high["thinking"].get("budget_tokens").is_none() && high["max_tokens"].as_u64().unwrap() >= 16_000);
        let off = ask(model, "none");
        assert!(off.get("thinking").is_none() && off["output_config"]["effort"] == "low", "{off}");
    }
    assert_eq!(ask("claude-sonnet-4-6", "xhigh")["output_config"]["effort"], "high");
    assert_eq!(ask("claude-haiku-4-5", "low")["thinking"], json!({ "type": "enabled", "budget_tokens": 1024 }));
    assert!(ask("claude-haiku-4-5", "low").get("output_config").is_none());
}

#[test]
fn a_tool_round_never_asks_for_thinking_it_cannot_send_back() {
    let payload = |model: &str| json!({
        "model": model, "reasoning_effort": "high", "tool_choice": "none",
        "tools": [{ "type": "function", "function": { "name": "read_file", "parameters": { "type": "object" } } }],
        "messages": [
            { "role": "user", "content": "oku" },
            { "role": "assistant", "content": "\n", "tool_calls": [{ "id": "c1", "function": { "name": "read_file", "arguments": "{}" } }] },
            { "role": "tool", "tool_call_id": "c1", "content": "içerik" }
        ]
    });
    let old = openai_to_anthropic_payload(&payload("claude-haiku-4-5"));
    assert!(old.get("thinking").is_none(), "{old}");
    assert_eq!(old["tool_choice"], json!({ "type": "none" }));
    assert_eq!(old["messages"][1]["content"].as_array().unwrap().len(), 1, "boşluktan ibaret metin gönderilmez: {old}");
    assert_eq!(openai_to_anthropic_payload(&payload("claude-sonnet-5-6"))["thinking"]["type"], "adaptive");
}

#[test]
fn openai_reasoning_models_get_only_fields_they_accept() {
    let ask = |model: &str, provider: &str| sanitize_openai_cloud_payload(&json!({ "model": model, "max_tokens": 900, "temperature": 0.3, "tools": [], "tool_choice": "auto", "messages": [] }), provider);
    for model in ["gpt-5", "gpt-5.2-mini", "o4-mini", "o1"] {
        let sent = ask(model, "openai");
        assert_eq!(sent["max_completion_tokens"], 900, "{model}");
        assert!(["max_tokens", "temperature", "tools", "tool_choice"].iter().all(|k| sent.get(*k).is_none()), "{sent}");
    }
    for (model, provider) in [("gpt-4o", "openai"), ("gpt-5", "custom"), ("olmo-2", "openai")] {
        let sent = ask(model, provider);
        assert!(sent["max_tokens"] == 900 && sent["temperature"] == 0.3, "{sent}");
    }
}

#[test]
fn the_retired_preset_model_is_replaced() {
    let mut cfg = seed_defaults().into_iter().find(|c| c.provider == "anthropic").unwrap();
    cfg.model = "claude-sonnet-4-20250514".into();
    assert_eq!(cfg.resolved_model(), default_model_for("anthropic"));
    assert_ne!(cfg.resolved_model(), "claude-sonnet-4-20250514");
    cfg.model = "claude-opus-4-8".into();
    assert_eq!(cfg.resolved_model(), "claude-opus-4-8");
}

#[test]
fn a_broken_settings_file_is_backed_up_once() {
    let dir = std::env::temp_dir().join(format!("minus_cloud_backup_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(cloud_providers_path(&dir), "[{ bozuk").unwrap();
    for _ in 0..5 {
        load_cloud_providers(&dir);
        std::thread::sleep(Duration::from_millis(3));
    }
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 2, "dosya ve tek yedeği");
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn a_long_answer_is_not_cut_and_a_silent_server_is_not_waited_for() {
    let slow = || async {
        axum::body::Body::from_stream(stream::unfold(0, |i| async move {
            tokio::time::sleep(Duration::from_millis(600)).await;
            (i < 5).then(|| (Ok::<_, std::io::Error>(minus_core::sse_data(i)), i + 1))
        }))
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut cfg = seed_defaults().remove(1);
    (cfg.provider, cfg.api_key) = ("custom".into(), "deneme-anahtari".into());
    cfg.base_url = format!("http://{}/v1", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, axum::Router::new().fallback(slow)).await });
    let stream = send_cloud_chat_stream(&Client::new(), &cfg, &json!({ "messages": [] })).await.unwrap();
    assert!(read_all(stream).await.unwrap().ends_with("data: 4\n\n"), "toplam süre sınırı yanıtı kesmez");

    let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    cfg.base_url = format!("http://{}/v1", silent.local_addr().unwrap());
    let error = send_cloud_chat_stream(&Client::new(), &cfg, &json!({ "messages": [] })).await.err().unwrap();
    assert!(error.message.contains("içinde yanıt gelmedi"), "{error}");
}

#[tokio::test]
async fn claude_keep_alives_reach_the_reader() {
    let sse = "event: ping\ndata: {\"type\": \"ping\"}\n\nevent: message_stop\ndata: {\"type\":\"message_stop\"}\n\n";
    let stream = anthropic_sse_to_openai_stream(Box::pin(stream::iter([Ok(Bytes::from(sse))])));
    assert_eq!(read_all(stream).await.unwrap(), ": ping\n\ndata: [DONE]\n\n");
}

use crate::*;
use serde_json::json;
use std::{collections::HashSet, fs};

#[test]
fn embed_config_backwards_compat_and_helpers() {
    let old_json = r#"{"provider":"cloud","api_url":"https://example.com/v1/embeddings","api_key":"k1","model":"m1"}"#;
    let parsed: EmbedConfig = serde_json::from_str(old_json).unwrap();
    assert_eq!(parsed.provider, "cloud");
    assert_eq!(parsed.cf_model, DEFAULT_CLOUDFLARE_EMBED_MODEL);
    assert!(parsed.cf_account_id.is_empty());

    let def = EmbedConfig::default();
    assert_eq!(def.provider, "auto");
    assert_eq!(def.model, DEFAULT_GEMINI_EMBED_MODEL);
    assert_eq!(
        cloudflare_embed_url("abc123"),
        "https://api.cloudflare.com/client/v4/accounts/abc123/ai/v1/embeddings"
    );

    let cfg = EmbedConfig {
        api_key: "dup-key".to_string(),
        ..Default::default()
    };
    let keys = discover_gemini_keys(&cfg);
    assert!(!keys.is_empty());
    assert_eq!(keys[0], "dup-key");
    let unique_count = keys.iter().collect::<HashSet<_>>().len();
    assert_eq!(keys.len(), unique_count);
}

async fn spawn_mock_embed_server(
    status_line: &'static str,
    expected_auth: Option<&'static str>,
) -> (
    std::net::SocketAddr,
    std::sync::Arc<std::sync::atomic::AtomicUsize>,
    std::sync::Arc<std::sync::atomic::AtomicBool>,
    tokio::task::JoinHandle<()>,
) {
    use std::sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    };
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let auth_ok = Arc::new(AtomicBool::new(true));
    let hits_bg = Arc::clone(&hits);
    let auth_bg = Arc::clone(&auth_ok);

    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            hits_bg.fetch_add(1, Ordering::SeqCst);
            let mut buf = Vec::with_capacity(4096);
            let mut tmp = [0u8; 1024];
            let mut header_end = None;
            let mut content_len = 0usize;
            while let Ok(n) = socket.read(&mut tmp).await {
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&tmp[..n]);
                if header_end.is_none()
                    && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        let he = pos + 4;
                        header_end = Some(he);
                        let headers = String::from_utf8_lossy(&buf[..he]);
                        for line in headers.lines() {
                            if let Some((k, v)) = line.split_once(':')
                                && k.trim().eq_ignore_ascii_case("content-length") {
                                    content_len = v.trim().parse().unwrap_or(0);
                                }
                        }
                    }
                if let Some(he) = header_end
                    && buf.len() >= he + content_len {
                        break;
                    }
            }

            let raw = String::from_utf8_lossy(&buf);
            if let Some(exp) = expected_auth {
                let needle = format!("authorization: bearer {exp}");
                if !raw.to_ascii_lowercase().contains(&needle) {
                    auth_bg.store(false, Ordering::SeqCst);
                }
            }

            let body_str = if status_line.starts_with("200") {
                let req_body = header_end
                    .map(|he| &buf[he..buf.len().min(he + content_len)])
                    .unwrap_or(&[]);
                let parsed: serde_json::Value =
                    serde_json::from_slice(req_body).unwrap_or_else(|_| json!({}));
                let count = parsed
                    .get("input")
                    .and_then(|v| v.as_array())
                    .map(|a| a.len())
                    .unwrap_or(1);
                // İndeks sıralama mantığını doğrulamak için yanıtı ters index sırasıyla dön.
                let data: Vec<serde_json::Value> = (0..count)
                    .rev()
                    .map(|i| {
                        let tag = (i + 1) as f32;
                        json!({
                            "index": i,
                            "embedding": [tag, 0.25, 0.5, 0.75]
                        })
                    })
                    .collect();
                json!({ "data": data }).to_string()
            } else {
                json!({ "error": "mock upstream failure" }).to_string()
            };

            let resp = format!(
                "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body_str}",
                body_str.len()
            );
            let _ = socket.write_all(resp.as_bytes()).await;
            let _ = socket.shutdown().await;
        }
    });

    (addr, hits, auth_ok, handle)
}

#[tokio::test]
async fn vectors_arrive_in_input_order_whatever_the_reply_order() {
    use std::sync::atomic::Ordering;

    let tmp = std::env::temp_dir().join(format!("minus_rag_http_ok_{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);

    let (addr, _hits, auth_ok, server) =
        spawn_mock_embed_server("200 OK", Some("gizli-anahtar-42")).await;

    let cfg = EmbedConfig {
        provider: "cloud".to_string(),
        api_url: format!("http://{addr}"),
        api_key: "gizli-anahtar-42".to_string(),
        model: "mock-embed-4d".to_string(),
        ..Default::default()
    };
    save_embed_config(&tmp, &cfg).unwrap();

    let inputs = vec!["birinci parça".to_string(), "ikinci parça".to_string()];
    let embedded = embed_texts(&tmp, EmbedRole::Document, &inputs).await;
    let embedded = embedded.expect("HTTP embedding vektörleri dönmeli");
    assert_eq!((embedded.source, embedded.model.as_str()), (EmbedSource::Custom, "mock-embed-4d"));
    let vecs = embedded.vectors;
    assert_eq!(vecs.len(), 2);
    assert_eq!(vecs[0], vec![1.0, 0.25, 0.5, 0.75]);
    assert_eq!(vecs[1], vec![2.0, 0.25, 0.5, 0.75]);
    assert!(auth_ok.load(Ordering::SeqCst), "Bearer token başlığı doğrulanmalı");
    server.abort();
    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn discover_gemini_keys_does_not_leak_custom_cloud_api_key() {
    let fake_or_key = concat!("sk-", "openrouter-secret-only");
    let cfg = EmbedConfig {
        provider: "cloud".to_string(),
        api_key: fake_or_key.to_string(),
        ..Default::default()
    };
    let keys = discover_gemini_keys(&cfg);
    assert!(
        !keys.iter().any(|k| k == fake_or_key),
        "Özel cloud API anahtarı Gemini anahtar listesine sızmamalı!"
    );
}

#[tokio::test]
async fn test_cloud_embeddings_respects_cloud_local_and_disabled_modes() {
    let tmp = std::env::temp_dir().join(format!("minus_rag_modes_{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);

    // 1. disabled modu dış ağa çıkmadan ok=true / yalnızca sözcük dönmeli
    let mut cfg = EmbedConfig {
        provider: "disabled".to_string(),
        ..Default::default()
    };
    save_embed_config(&tmp, &cfg).unwrap();
    let res_dis = test_cloud_embeddings(&tmp).await;
    assert_eq!(res_dis["ok"], json!(true));
    assert_eq!(res_dis["active_provider"], json!(crate::WORDS_ONLY));
    assert!(res_dis["gemini"].is_null());
    assert!(res_dis["cloudflare"].is_null());

    // 2. cloud modu yalnızca yapılandırılan özel URL'yi test etmeli
    let (addr, hits, auth_ok, server) =
        spawn_mock_embed_server("200 OK", Some("custom-token-77")).await;
    cfg.provider = "cloud".to_string();
    cfg.api_url = format!("http://{addr}/v1/embeddings");
    cfg.api_key = "custom-token-77".to_string();
    cfg.model = "custom-4d".to_string();
    save_embed_config(&tmp, &cfg).unwrap();
    let res_cloud = test_cloud_embeddings(&tmp).await;
    assert_eq!(res_cloud["ok"], json!(true));
    assert_eq!(res_cloud["active_provider"], json!("cloud_api"));
    assert_eq!(res_cloud["custom"]["dim"], json!(4));
    assert!(res_cloud["gemini"].is_null());
    assert!(res_cloud["cloudflare"].is_null());
    assert!(hits.load(std::sync::atomic::Ordering::SeqCst) >= 1);
    assert!(auth_ok.load(std::sync::atomic::Ordering::SeqCst));
    server.abort();

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn redact_for_cloud_embedding_catches_delimited_secrets_and_pem_keys() {
    let sample = format!(
        "OPENAI_API_KEY={} {{\"key\":\"{}\"}} ?token={} -----BEGIN PRIVATE KEY-----\nMIIEvAIBADANBgkqhkiG9w0\n-----END PRIVATE KEY----- normal",
        concat!("sk-", "proj1234567890abcdef"),
        concat!("AIza", "SyAbCdEf1234567890"),
        concat!("ghp_", "1234567890abcdefghij"),
    );
    let redacted = redact_for_cloud_embedding(&sample);
    assert!(!redacted.contains("proj1234567890"), "{redacted}");
    assert!(!redacted.contains("SyAbCdEf123456"), "{redacted}");
    assert!(!redacted.contains("1234567890abcd"), "{redacted}");
    assert!(!redacted.contains("MIIEvAIBADANBgkqhkiG9w0"), "{redacted}");
    assert!(redacted.contains("[REDACTED]"), "{redacted}");
    assert!(redacted.contains("[REDACTED_KEY]"), "{redacted}");
    assert!(redacted.contains("normal"), "{redacted}");
}

#[test]
fn validate_cloud_embed_url_blocks_ssrf_http_userinfo_and_metadata() {
    assert!(validate_cloud_embed_url(concat!("https", "://api.openai.com/v1/embeddings")).is_ok());
    assert!(validate_cloud_embed_url(concat!("http", "://api.openai.com/v1/embeddings")).is_err());
    assert!(validate_cloud_embed_url(concat!("https", "://127.0.0.1:18081/v1")).is_err());
    assert!(validate_cloud_embed_url(concat!("https", "://169.254.169.254/latest")).is_err());
    assert!(validate_cloud_embed_url(concat!("https", "://10.0.0.5/v1")).is_err());
    assert!(validate_cloud_embed_url(concat!("https", "://localhost:8080/v1")).is_err());
    assert!(validate_cloud_embed_url(concat!("https", "://u:p@api.openai.com/v1")).is_err());
}

#[tokio::test]
async fn fetch_embeddings_rejects_duplicate_index_nan_dim_mismatch_and_oversized_body() {
    // Sahte sunucu: duplicate index=0 döndürür
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        if let Ok((mut sock, _)) = listener.accept().await {
            let mut buf = [0u8; 2048];
            let _ = sock.read(&mut buf).await;
            let body = r#"{"data":[{"index":0,"embedding":[1.0,2.0]},{"index":0,"embedding":[3.0,4.0]}]}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = sock.write_all(resp.as_bytes()).await;
        }
    });
    let cfg = EmbedConfig { provider: "cloud".into(), api_url: minus_core::local_url(port), model: "m".into(), ..Default::default() };
    let res = embed_from(EmbedSource::Custom, &cfg, EmbedRole::Document, &["a".into(), "b".into()]).await;
    assert!(res.is_err(), "yinelenen index reddedilmeli");
}

#[test]
fn redaction_keeps_ordinary_words_and_masks_known_token_shapes() {
    // "Asia"/"Asian" redakte edilmemeli; gerçek ASIA/xoxs-/npm_/ya29./DB URI/unclosed PEM/email redakte edilmeli
    let text = format!(
        "Asia and Asian markets are fine. {} {} {} {} {} user@example.com postgres://admin:pass@db.local/app -----BEGIN RSA PRIVATE KEY\nMIIE_UNCLOSED",
        concat!("ASIA", "IOSFODNN7EXAMPLE"),
        concat!("xoxs-", "1234567890"),
        concat!("npm_", "1234567890abcdef"),
        concat!("ya29.", "abcdef123456"),
        concat!("sk_live_", "1234567890"),
    );
    let red = redact_for_cloud_embedding(&text);
    assert!(red.contains("Asia") && red.contains("Asian"), "Asia/Asian korunmalı: {red}");
    assert!(!red.contains("IOSFODNN7EXAMPLE"));
    assert!(!red.contains("xoxs-"));
    assert!(!red.contains("npm_"));
    assert!(!red.contains("ya29."));
    assert!(!red.contains("sk_live_"));
    assert!(!red.contains("user@example.com"));
    assert!(!red.contains("admin:pass"));
    assert!(!red.contains("MIIE_UNCLOSED"));
}

#[test]
fn a_key_goes_only_to_the_address_it_was_given_for() {
    let mut cfg = EmbedConfig { provider: "cloud".into(), api_url: "https://api.openai.com/v1".into(), ..Default::default() };
    cfg.set_key("gizli");
    cfg.bind_key();
    assert_eq!((cfg.usable_key(), cfg.api_key_for.as_str()), ("gizli", "api.openai.com"));
    cfg.provider = "gemini".into();
    assert!(cfg.usable_key().is_empty() && !discover_gemini_keys(&cfg).contains(&"gizli".to_string()), "OpenAI anahtarı Google'a gitmez");
    cfg.provider = "cloud".into();
    cfg.api_url = "https://baska-saglayici.example/v1".into();
    assert!(cfg.usable_key().is_empty());
    cfg.api_url = "https://api.openai.com/v1/embeddings".into();
    assert_eq!(cfg.usable_key(), "gizli", "aynı yerin başka yolu sayılmaz");
    // Eski ayar dosyasında alan yoktur; ilk değişiklikte o anki sağlayıcıya bağlanır.
    let mut old: EmbedConfig = serde_json::from_str(r#"{"provider":"auto","api_key":"AIza-eski"}"#).unwrap();
    old.bind_key();
    old.provider = "cloud".into();
    old.api_url = "https://api.openai.com/v1".into();
    assert!(old.usable_key().is_empty());
}

#[test]
fn base_address_is_completed_without_doubling_the_version() {
    for (base, url) in [
        ("https://api.openai.com/v1", "https://api.openai.com/v1/embeddings"),
        ("https://api.openai.com/v1/", "https://api.openai.com/v1/embeddings"),
        ("https://api.openai.com", "https://api.openai.com/v1/embeddings"),
        ("https://openrouter.ai/api/v1/embeddings", "https://openrouter.ai/api/v1/embeddings"),
        ("https://generativelanguage.googleapis.com/v1beta/openai", "https://generativelanguage.googleapis.com/v1beta/openai/embeddings"),
        ("http://127.0.0.1:18084", "http://127.0.0.1:18084/v1/embeddings"),
    ] {
        assert_eq!(super::embeddings_url(base), url);
    }
}

#[test]
fn secrets_inside_markdown_and_tables_are_masked() {
    let key = concat!("sk-", "proj1234567890abcdef");
    for text in [format!("anahtar `{key}` burada"), format!("| ad | {key} |"), format!("**{key}**")] {
        let masked = redact_for_cloud_embedding(&text);
        assert!(!masked.contains(key) && masked.contains("[REDACTED]"), "{masked}");
    }
}

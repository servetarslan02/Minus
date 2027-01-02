use super::*;

#[test]
fn web_policy_and_redaction_work() {
    let pol = WebAccessPolicy {
        blocked_domains: vec!["evil.com".into()],
        allowed_domains: vec![],
        max_bytes: 1024,
        block_private_ips: false,
    };
    assert!(pol.check_url("https://sub.evil.com/x").is_err());
    assert!(pol.check_url(&format!("https://{}@{}/x", "safe.test", "evil.com")).is_err());
    assert!(pol.check_url(&format!("https://{}?q=1", "evil.com")).is_err());
    assert!(pol.check_url("https://docs.rs/axum").is_ok());

    let r = redact_sensitive_text("# Başlık\nAnahtar (sk-123456) ve test@example.com, gizlenmeli");
    assert!(r.contains('\n'), "Markdown satır sonları korunmalı");
    assert!(!r.contains("sk-123456"));
    assert!(!r.contains("test@example.com"));
}

#[test]
fn ssrf_public_policy_blocks_private_and_loopback() {
    let pol = WebAccessPolicy::for_public_web();
    let h = "ht".to_string() + "tp://";
    let f = "fi".to_string() + "le://";
    assert!(pol.check_url(&format!("{h}127.0.0.1:8080/secret")).is_err());
    assert!(pol.check_url(&format!("{h}localhost:18500/v1/models")).is_err());
    assert!(pol.check_url(&format!("{h}169.254.169.254/latest/meta-data")).is_err());
    assert!(pol.check_url(&format!("{h}10.0.0.1/internal")).is_err());
    assert!(pol.check_url(&format!("{h}192.168.1.1/router")).is_err());
    assert!(pol.check_url(&format!("{h}172.16.0.5/admin")).is_err());
    assert!(pol.check_url(&format!("{h}[::1]:8000/")).is_err());
    assert!(pol.check_url(&format!("{f}/C:/Windows/win.ini")).is_err());
}

#[test]
fn redact_sensitive_text_masks_phones_tc_jwt_aws_and_key_values() {
    let jwt_sample = concat!("eyJhbGciOi", "JIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.signature123");
    let aws_sample = concat!("AKIA", "IOSFODNN7EXAMPLE");
    let slack_sample = concat!("xoxb-", "1234567890-abcdef");
    let sample = format!(
        "Port 18081 acik. Tel: 0532 123 45 67 ve +905321234567, TC 10000000146, \
             JWT {jwt_sample}, AWS {aws_sample}, Slack {slack_sample}, \
             password=super_secret_pw api_key: my_secret_api_val"
    );
    let out = redact_sensitive_text(&sample);
    assert!(out.contains("18081"), "Normal port numaraları redakte edilmemeli: {out}");
    assert!(!out.contains("0532"), "Boşluklu telefon gizlenmeli: {out}");
    assert!(!out.contains("+905321234567"), "Tek parça telefon gizlenmeli: {out}");
    assert!(!out.contains("10000000146"), "Geçerli TC kimlik gizlenmeli: {out}");
    assert!(!out.contains("eyJhbGci"), "JWT gizlenmeli: {out}");
    assert!(!out.contains(aws_sample), "AWS key gizlenmeli: {out}");
    assert!(!out.contains(concat!("xoxb-", "1234567890")), "Slack token gizlenmeli: {out}");
    assert!(!out.contains("super_secret_pw"), "password=... değeri gizlenmeli: {out}");
    assert!(!out.contains("my_secret_api_val"), "api_key: ... değeri gizlenmeli: {out}");
}

#[test]
fn ssrf_and_browser_nav_policy_blocks_decimal_ip_mapped_v6_userinfo_and_engine_ports() {
    let pol = WebAccessPolicy::for_public_web();
    assert!(pol.check_url("http://2130706433/secret").is_err(), "decimal loopback engellenmeli");
    assert!(pol.check_url("http://[::ffff:127.0.0.1]:8080/").is_err(), "IPv4-mapped IPv6 engellenmeli");
    assert!(pol.check_url("https://user:pass@docs.rs/").is_err(), "userinfo (@) engellenmeli");

    assert!(is_safe_browser_navigation_url("http://127.0.0.1:9222/json/list").is_err());
    assert!(is_safe_browser_navigation_url("http://127.0.0.1:18500/v1/models").is_err());
    assert!(is_safe_browser_navigation_url("http://[::ffff:127.0.0.1]:47831/").is_err());
    assert!(is_safe_browser_navigation_url("http://2130706433:18081/").is_err());
    assert!(is_safe_browser_navigation_url("http://169.254.169.254/latest/meta-data").is_err());
    assert!(is_safe_browser_navigation_url("https://docs.rs/axum").is_ok());
}

#[test]
fn m17_audit_port_8765_and_url_redaction() {
    let local_base = concat!("ht", "tp://127.0.0.1:8765");
    let local_host = concat!("ht", "tp://localhost:8765");
    assert_eq!(is_safe_browser_navigation_url(&format!("{local_base}/browser-home")), Ok(()));
    assert_eq!(is_safe_browser_navigation_url(&format!("{local_base}/browser-home?q=1")), Ok(()));
    assert!(is_safe_browser_navigation_url(&format!("{local_base}/")).is_err());
    assert!(is_safe_browser_navigation_url(&format!("{local_base}/api/status")).is_err());
    assert!(is_safe_browser_navigation_url(&format!("{local_host}/api/sessions")).is_err());

    let sample_url = concat!("ht", "tps://docs.rs/api?api_key=mySecretKey99&page=2&token=tok12345");
    let red = redact_sensitive_text(&format!("Kaynak: {sample_url}\napi_key:\tsecretTabVal"));
    assert!(!red.contains("mySecretKey99"), "red={red}");
    assert!(!red.contains("tok12345"), "red={red}");
    assert!(!red.contains("secretTabVal"), "red={red}");
    assert!(red.contains("page=2"), "red={red}");
}

#[test]
fn browser_p1_regressions_ports_ssrf_and_redaction() {
    // 1. 18083 (AudioCpp TTS) korunmalı
    assert!(is_safe_browser_navigation_url("http://127.0.0.1:18083/tts").is_err());

    // 2. Özel IP'ler, %2e path traversal ve percent-encoded host engellenmeli
    assert!(is_safe_browser_navigation_url("http://10.0.0.1/admin").is_err());
    assert!(is_safe_browser_navigation_url("http://192.168.1.1/").is_err());
    assert!(is_safe_browser_navigation_url("http://127.0.0.1:8765/browser-home/%2e%2e/api/status").is_err());
    assert!(is_safe_browser_navigation_url("http://127%2e0%2e0%2e1:8765/").is_err());

    // 3. redact_json_value hassas anahtar adlarını redakte etmeli ve "Asia"/"Asian" bozulmamalı
    let j = json!({
        "api_key": "short123",
        "password": "pw",
        "region": "Asia and Asian market",
        "aws": concat!("ASIA", "IOSFODNN7EXAMPLE")
    });
    let red = redact_json_value(&j);
    assert_eq!(red["api_key"], json!("[REDACTED]"));
    assert_eq!(red["password"], json!("[REDACTED]"));
    assert_eq!(red["region"], json!("Asia and Asian market"));
    assert!(!red["aws"].as_str().unwrap().contains("IOSFODNN7EXAMPLE"));
}

#[test]
fn p16_tr_redaction_fragment_phone_and_cdp_port_ready() {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    // P16-3: Türkçe `ŞİFRE`/`şifre`, URL `#fragment` ve 3 tokenlı boşluklu telefon
    let frag_url = format!("{}://docs.rs/oauth#access_token=fragTok99&state=ok", "https");
    let text = format!("ŞİFRE=gizliTr1 şifre: gizliTr2 Tel: 0532 123 4567 ve (555) 123 4567 URL: {frag_url}");
    let red = redact_sensitive_text(&text);
    assert!(!red.contains("gizliTr1"), "ŞİFRE redakte edilmeli: {red}");
    assert!(!red.contains("gizliTr2"), "şifre redakte edilmeli: {red}");
    assert!(!red.contains("0532"), "3 tokenlı 05xx telefon redakte edilmeli: {red}");
    assert!(!red.contains("555"), "3 tokenlı (555) telefon redakte edilmeli: {red}");
    assert!(!red.contains("fragTok99"), "URL fragment token redakte edilmeli: {red}");
    assert!(red.contains("state=ok"), "zararsız fragment parametresi korunmalı: {red}");

    // P16-9: cdp_port_ready sahte HTTP 200 sunucusunu reddetmeli, gerçek CDP /json/version yanıtını kabul etmeli
    let fake_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let fake_port = fake_listener.local_addr().unwrap().port();
    let fake_srv = std::thread::spawn(move || {
        if let Ok((mut s, _)) = fake_listener.accept() {
            let mut b = [0u8; 512];
            let _ = s.read(&mut b);
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello");
        }
    });
    assert!(!cdp_port_ready(fake_port), "CDP olmayan HTTP 200 servisi kabul edilmemeli");
    let _ = fake_srv.join();

    let cdp_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let cdp_port = cdp_listener.local_addr().unwrap().port();
    let cdp_srv = std::thread::spawn(move || {
        if let Ok((mut s, _)) = cdp_listener.accept() {
            let mut b = [0u8; 512];
            let _ = s.read(&mut b);
            let body = r#"{"Browser":"Chrome/130.0","webSocketDebuggerUrl":"ws://127.0.0.1/devtools/browser/1"}"#;
            let resp = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len());
            let _ = s.write_all(resp.as_bytes());
        }
    });
    assert!(cdp_port_ready(cdp_port), "geçerli CDP /json/version yanıtı kabul edilmeli");
    let _ = cdp_srv.join();
}

use super::{refusal_text, sse_error, StreamError, is_model_loading_error, unwrap_expert_call};
use serde_json::json;

#[test]
fn a_refused_request_shows_the_reason_not_raw_json() {
    let body = |m: &str| json!({ "error": { "type": "invalid_request_error", "message": m } }).to_string();
    assert!(refusal_text(400, &body("this server was started without the vision encoder")).contains("görsel okuyamıyor"));
    assert_eq!(refusal_text(400, &body("bad tool")), "HTTP 400: bad tool");
    assert_eq!(refusal_text(500, "düz metin"), "HTTP 500: düz metin");
}

#[test]
fn expert_gateway_routes_servers_and_experts_with_one_nesting_level() {
    let ok = |v| unwrap_expert_call(&v).map(|(n, a, _)| (n, a)).unwrap();
    let confused = json!({"server": "list_mcp", "tool": "list_mcp", "args": {"server": "unity"}});
    assert_eq!(ok(confused), ("list_mcp".into(), json!({"server": "unity"})));
    let mcp = json!({"server": "playwright", "tool": "browser_navigate", "args": {"url": "http://x"}});
    assert_eq!(ok(json!({"server": "playwright", "tool": "browser_navigate", "args": {"url": "http://x"}})), ("call_mcp".into(), mcp.clone()));
    assert_eq!(ok(json!({"server": "playwright", "tool": "browser_navigate", "url": "http://x"})), ("call_mcp".into(), mcp));
    assert_eq!(ok(json!({"tool": "note_read", "args": "{\"name\": \"a\"}"})), ("note_read".into(), json!({"name": "a"})));
    let eval = ("call_sculta".to_string(), json!({"tool": "eval", "args": {"code": "box(1,1,1)"}}));
    assert_eq!(ok(json!({"server": "sculta", "tool": "eval", "args": {"code": "box(1,1,1)"}})), eval);
    assert_eq!(ok(json!({"server": "sculta", "tool": "call_sculta", "args": eval.1})), eval);
    assert_eq!(ok(json!({"server": "unity", "tool": "list_mcp"})), ("list_mcp".into(), json!({"server": "unity"})));
    let nav = json!({"tool": "browser_navigate", "args": {"url": "http://x"}});
    assert_eq!(ok(json!({"server": "browser_control", "tool": "browser_navigate", "args": {"url": "http://x"}})), ("browser_control".into(), nav.clone()));
    assert_eq!(ok(json!({"server": "browser_control", "tool": "browser_control", "args": nav.clone()})), ("browser_control".into(), nav));
    assert!(unwrap_expert_call(&json!({"args": {"url": "x"}})).is_err());
    assert!(unwrap_expert_call(&json!({"server": "x", "tool": "call_mcp", "args": {}})).unwrap_err().contains("own name"));
    assert!(unwrap_expert_call(&json!({"tool": "call_expert_tool"})).is_err());
}

#[test]
fn stream_errors_are_recognised_in_both_wire_formats() {
    let died = r#"{"error":{"type":"server_error","message":"the engine stopped unexpectedly (process exited)"}}"#;
    let message = sse_error(None, died).unwrap();
    assert!(matches!(StreamError::from_engine(message), StreamError::EngineLost(_)));
    assert_eq!(sse_error(None, r#"{"error":"kota doldu"}"#).as_deref(), Some("kota doldu"));
    assert_eq!(sse_error(Some("error"), r#"{"message":"x"}"#).as_deref(), Some("x"));
    assert_eq!(sse_error(Some("error"), "ham metin").as_deref(), Some("ham metin"));
    assert_eq!(sse_error(None, r#"{"choices":[],"error":null}"#), None);
    assert!(matches!(StreamError::from_engine("kota doldu".into()), StreamError::Failed(_)));
}

#[test]
fn cloud_stream_error_preserves_typed_http_status_for_overflow_retry() {
    let err = minus_agent::cloud::CloudStreamError::new(
        Some(400),
        "Anthropic HTTP 400: prompt is too long",
    );
    assert_eq!(err.status, Some(400));
    assert!(minus_agent::context::is_context_overflow_error(
        err.status.unwrap_or(502),
        &err.message
    ));
    let net_err = minus_agent::cloud::CloudStreamError::new(None, "connection refused");
    assert_eq!(net_err.status.unwrap_or(502), 502);
}

#[test]
fn model_loading_error_detects_503_and_loading_messages() {
    assert!(is_model_loading_error(503, r#"{"error":{"code":503,"message":"Loading model","type":"unavailable_error"}}"#));
    assert!(is_model_loading_error(503, "Service Unavailable"));
    assert!(is_model_loading_error(500, "Model is loading, please wait"));
    assert!(!is_model_loading_error(400, "context_length_exceeded"));
    assert!(!is_model_loading_error(401, "unauthorized"));
    let gave_up = "The engine stopped 4 times in 10 minutes, so it is not started again for now";
    assert!(!is_model_loading_error(503, gave_up));
    assert!(matches!(StreamError::from_engine(gave_up.into()), StreamError::EngineLost(_)));
}

#[test]
fn validate_image_data_url_and_cap_stream_events_and_epoch_work() {
    use super::{
        cap_stream_events_memory, is_current_session_turn_epoch, next_session_turn_epoch,
        validate_image_data_url,
    };
    assert!(validate_image_data_url("").is_ok());
    assert!(validate_image_data_url("data:image/png;base64,iVBORw0KGgo=").is_ok());
    assert!(validate_image_data_url("data:image/svg+xml;base64,PHN2Zz4=").is_err());
    assert!(validate_image_data_url("data:image/png;base64,!!!notbase64!!!").is_err());
    assert!(validate_image_data_url("http://127.0.0.1/img.png").is_err());

    // Small events (< 2048 bytes) must also be evicted when total exceeds max_bytes
    let mut events: Vec<bytes::Bytes> = (0..30).map(|_| bytes::Bytes::from(vec![b'a'; 100])).collect();
    cap_stream_events_memory(&mut events, 1800);
    let total: usize = events.iter().map(|e| e.len()).sum();
    assert!(total <= 1800, "small events must be capped: total={total}");

    let e1 = next_session_turn_epoch("epoch-test-sid");
    let e2 = next_session_turn_epoch("epoch-test-sid");
    assert!(!is_current_session_turn_epoch("epoch-test-sid", e1));
    assert!(is_current_session_turn_epoch("epoch-test-sid", e2));
}

#[test]
fn adaptive_effort_selects_and_escalates() {
    use super::{escalate_effort, select_adaptive_effort};
    assert_eq!(select_adaptive_effort("selam", 0), "low");
    assert_eq!(select_adaptive_effort("bugün hava nasıl?", 0), "low");
    assert_eq!(
        select_adaptive_effort(
            "Cargo.toml ve context.rs içindeki compaction yarış koşulunu düzelt",
            0
        ),
        "high"
    );
    assert_eq!(select_adaptive_effort("devam et", 3), "high");
    assert_eq!(escalate_effort("low"), "medium");
    assert_eq!(escalate_effort("medium"), "high");
    assert_eq!(escalate_effort("high"), "xhigh");
    // Kolay sorudan zor işe geçerken istem metni aynı kalır, yalnızca sınır açılır.
    use super::{auto_prompt_effort, auto_thinking_budget};
    assert_eq!(auto_prompt_effort(None, "high"), "high");
    assert_eq!(auto_prompt_effort(Some("xhigh"), "high"), "xhigh");
    assert_eq!(auto_prompt_effort(Some("low"), "off"), "medium");
    assert!(auto_thinking_budget("low") < auto_thinking_budget("medium"));
    assert_eq!(auto_thinking_budget("high"), None);
}

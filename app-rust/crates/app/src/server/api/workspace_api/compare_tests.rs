use super::*;

#[test]
fn a_cut_off_thought_is_not_shown_as_the_answer() {
    let reply = |content: &str, thought: &str| json!({ "choices": [{ "message": { "content": content, "reasoning_content": thought } }] });
    assert_eq!(compare_answer(&reply("dört", "2+2")), "dört");
    assert!(compare_answer(&reply("", "2+2")).starts_with("*Model yanıtı yazamadan"));
    assert_eq!(compare_answer(&reply("", "")), "");
}

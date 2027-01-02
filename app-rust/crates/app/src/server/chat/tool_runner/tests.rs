use super::*;

#[test]
fn a_dropped_tool_is_recorded_as_cancelled() {
    let tasks = crate::v4::system::global_tool_tasks();
    let row = |id: &str| tasks.list().as_array().unwrap().iter().find(|t| t["id"] == id).unwrap()["status"].clone();
    let (first, second) = (ToolTaskGuard::start("sohbet-a", "call_0_0", "grep"), ToolTaskGuard::start("sohbet-b", "call_0_0", "grep"));
    drop(first);
    assert_eq!((row("sohbet-a:call_0_0"), row("sohbet-b:call_0_0")), (json!("cancelled"), json!("running")), "aynı çağrı kimliği başka sohbeti etkilemez");
    second.finish(true, "çıktı");
    assert_eq!(row("sohbet-b:call_0_0"), "completed");
}

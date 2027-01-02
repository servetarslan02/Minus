use super::*;

/// Bu metin her isteğe girer: kısa kalmalı, hiçbir aracın adı da kaybolmamalı.
#[test]
fn the_tool_list_is_short_and_complete() {
    let schema = builtin_agent_tools_schema();
    let text = schema.to_string();
    assert_eq!(text, builtin_agent_tools_schema().to_string(), "turlar arasında değişirse önbellek düşer");
    assert_eq!(schema.as_array().unwrap().len(), 22);
    for name in [
        "browser_navigate_back", "browser_find", "browser_fill_form", "browser_select_option", "browser_hover", "browser_press_key", "browser_wait_for", "browser_take_screenshot", "browser_evaluate",
        "browser_console_messages", "browser_network_requests", "browser_tabs", "browser_resize", "browser_handle_dialog", "browser_mouse_wheel", "browser_mouse_click_xy", "browser_close",
        "capture_screenshot", "get_window_tree", "get_applications_and_windows_list", "open_application", "activate_element", "click_element", "type_into_element", "set_value",
        "wait_for_element", "wait_for_change", "scroll_element", "press_key_global", "mouse_drag", "execute_sequence", "spawn_subagent", "read_session", "note_write", "only_done", "replace_all", "tail_chars",
    ] {
        assert!(text.contains(name), "{name} şemadan düşmüş");
    }
    assert!(text.chars().count() < 12_550, "{} harf", text.chars().count());
}

//! Web, tarayıcı ve masaüstü araçları.

use minus_core::tool_names as tool;
use serde_json::{json, Value};

pub(super) fn outside_tools() -> Value {
    json!([
        {
            "type": "function",
            "function": {
                "name": tool::WEB_SEARCH,
                "description": "Searches the web; returns titles, URLs and snippets. Open a result with web_fetch_content.",
                "parameters": {
                    "type": "object",
                    "properties": { "query": { "type": "string" } },
                    "required": ["query"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": tool::WEB_FETCH_CONTENT,
                "description": "Reads a web page, PDF or YouTube transcript from a URL as clean Markdown text.",
                "parameters": {
                    "type": "object",
                    "properties": { "url": { "type": "string" } },
                    "required": ["url"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": tool::BROWSER_CONTROL,
                "description": "Controls a Chrome browser. Workflow: browser_navigate({url}), browser_snapshot({}) to read the page as a tree with [ref=e12] ids, then act with target='e12'. Tools: browser_navigate({url}), browser_navigate_back({}), browser_snapshot({depth?}), browser_find({text?, regex?}), browser_click({target, element?}), browser_type({target, text, submit?, element?}), browser_fill_form({fields: [{target, name, type, value}]}), browser_select_option({target, values: [...], element?}), browser_hover({target, element?}), browser_press_key({key}), browser_wait_for({text? | textGone? | time?}), browser_take_screenshot({fullPage?}), browser_evaluate({function: '() => ...'}), browser_console_messages({level: 'warning'|'info'|'error'}), browser_network_requests({filter?}), browser_tabs({action: 'list'|'new'|'select'|'close', index?, url?}), browser_resize({width, height}), browser_handle_dialog({accept, promptText?}), browser_mouse_wheel({deltaX, deltaY}), browser_mouse_click_xy({x, y}) 0-1000 in the last screenshot, browser_close({}). Prefer browser_snapshot over screenshots unless visual verification is needed.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "tool": { "type": "string", "description": "One of the tools above" },
                        "args": { "type": "object", "description": "That tool's arguments" }
                    },
                    "required": ["tool"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": tool::DESKTOP_CONTROL,
                "description": "Controls Windows desktop apps. Coordinates are 0-1000 within the last picture or tree shown, unless its result says otherwise. Actions return a fresh picture of the settled screen; don't capture after them. Tools: capture_screenshot({}) whole screen, ({x, y, width, height}) zoom, or ({title | monitor: 2}); get_window_tree({title? | process?, filter?}); get_applications_and_windows_list({}); open_application({app_name, path?}); activate_element({title}); click_element({x, y, button?, double?}) or ({selector: 'Button|Save', title?}); type_into_element({text, x?, y?, selector?, title?, clear_before_typing?, submit?}); set_value({selector, text}); press_key_global({key, title?, repeat?}); scroll_element({direction, amount?, x?, y?}); mouse_drag({start_x, start_y, end_x, end_y}); wait_for_element({selector}); wait_for_change({ms?}) for slow apps; execute_sequence({steps: [{tool, args}]}).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "tool": { "type": "string", "description": "One of the tools above" },
                        "args": { "type": "object", "description": "That tool's arguments" }
                    },
                    "required": ["tool"]
                }
            }
        }
    ])
}

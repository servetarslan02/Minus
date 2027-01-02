//! Tarayıcı aracı çağrılarını Playwright'ın beklediği biçime getirir.

use super::*;

/// Kod zaten bir işlev mi? `(a + b)` ve `functionName()` işlev değildir, `el => el.value` öyledir.
pub(super) fn is_js_function(code: &str) -> bool {
    let code = code.strip_prefix("async").filter(|r| r.starts_with([' ', '('])).map_or(code, str::trim_start);
    if code.strip_prefix("function").is_some_and(|r| r.starts_with([' ', '(', '*'])) {
        return true;
    }
    let after_params = if code.starts_with('(') {
        let mut depth = 0;
        let close = code.char_indices().find(|(_, c)| {
            depth += match c { '(' => 1, ')' => -1, _ => 0 };
            depth == 0
        });
        close.map(|(i, _)| &code[i + 1..])
    } else {
        Some(code.trim_start_matches(|c: char| c.is_alphanumeric() || c == '_' || c == '$')).filter(|r| r.len() < code.len())
    };
    after_params.is_some_and(|r| r.trim_start().starts_with("=>"))
}

/// Playwright bir işlev ister; model çoğu zaman yalnız ifadeyi ya da birkaç satır yazar. Son satırı ifade olan kodun değeri döner.
pub(super) fn as_js_function(code: &str) -> String {
    let c = code.trim();
    if is_js_function(c) {
        return c.to_string();
    }
    let body = c.trim_end_matches(';').trim_end();
    let statement = |s: &str| ["const ", "let ", "var ", "if ", "if(", "for ", "for(", "while", "return", "throw ", "try", "}", "function ", "class "].iter().any(|k| s.starts_with(k));
    if !body.contains(';') && !body.contains('\n') {
        return if statement(body) { format!("() => {{ {body} }}") } else { format!("() => ({body})") };
    }
    let has_return = body.split(|ch: char| !ch.is_alphanumeric() && ch != '_').any(|w| w == "return");
    match body.rfind(['\n', ';']).map(|i| body.split_at(i + 1)) {
        Some((head, last)) if !has_return && !last.trim().is_empty() && !statement(last.trim()) && !last.trim().starts_with(['.', ')', ']', '?', ':', '&', '|', '+']) => {
            format!("() => {{ {head} return ({}); }}", last.trim())
        }
        _ => format!("() => {{ {c} }}"),
    }
}

/// Modelin kısa/eski tarayıcı araç adlarını ve parametrelerini kurulu Playwright MCP (additionalProperties: false) şemasına çevirir.
pub(in super::super) fn normalize_playwright_tool_call(tool: &str, args: &Value) -> (String, Value) {
    let mut map = args.as_object().cloned().unwrap_or_default();
    let trim_tool = tool.trim();

    match trim_tool {
        "navigate" | "browser_navigate" => ("browser_navigate".to_string(), Value::Object(map)),
        "snapshot" | "browser_snapshot" => {
            promote_target(&mut map);
            ("browser_snapshot".to_string(), Value::Object(map))
        }
        "screenshot" | "browser_screenshot" | "browser_take_screenshot" => {
            screenshot_call(map)
        }
        "browser_console" | "browser_console_messages" => {
            if !map.contains_key("level") {
                map.insert("level".to_string(), json!("info"));
            }
            ("browser_console_messages".to_string(), Value::Object(map))
        }
        "browser_network" | "browser_network_requests" => {
            if !map.contains_key("static") {
                map.insert("static".to_string(), json!(false));
            }
            ("browser_network_requests".to_string(), Value::Object(map))
        }
        "browser_back" => ("browser_navigate_back".to_string(), json!({})),
        "browser_forward" => (
            "browser_evaluate".to_string(),
            json!({ "function": "() => { history.forward(); return location.href; }" }),
        ),
        "browser_reload" => (
            "browser_evaluate".to_string(),
            json!({ "function": "() => { location.reload(); return location.href; }" }),
        ),
        "browser_home" => {
            let url = map
                .get("url")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("about:blank");
            ("browser_navigate".to_string(), json!({ "url": url }))
        }
        "scroll" | "browser_scroll" => wheel_call(&map),
        "eval" | "browser_eval" | "browser_evaluate" => {
            evaluate_call(map)
        }
        "browser_select" | "browser_select_option" => {
            select_call(map)
        }
        "browser_fill_form" => fill_form_call(map),
        "browser_drag" => {
            drag_call(map)
        }
        "browser_new_tab" | "browser_switch_tab" | "browser_close_tab" | "browser_tabs" => tab_call(trim_tool, map),
        "click" | "browser_click" => click_call(map),
        "browser_mouse_click_xy" => {
            map.remove("element");
            ("browser_mouse_click_xy".to_string(), Value::Object(map))
        }
        "type" | "browser_type" => {
            promote_target(&mut map);
            ("browser_type".to_string(), Value::Object(map))
        }
        "browser_hover" => {
            promote_target(&mut map);
            ("browser_hover".to_string(), Value::Object(map))
        }
        "browser_wait_for" => {
            wait_call(map)
        }
        _ => (trim_tool.to_string(), Value::Object(map)),
    }
}

fn screenshot_call(mut map: serde_json::Map<String, Value>) -> (String, Value) {
    promote_target(&mut map);
    if !map.contains_key("filename")
        && let Some(p) = map.remove("path") {
            map.insert("filename".to_string(), p);
        }
    if !map.contains_key("scale") {
        map.insert("scale".to_string(), json!("css"));
    }
    map.remove("badges");
    ("browser_take_screenshot".to_string(), Value::Object(map))
}

fn evaluate_call(mut map: serde_json::Map<String, Value>) -> (String, Value) {
    promote_target(&mut map);
    if !map.contains_key("function")
        && let Some(code_val) = map
            .remove("code")
            .or_else(|| map.remove("expression"))
            .or_else(|| map.remove("script"))
            && let Some(code) = code_val.as_str() {
                map.insert("function".to_string(), json!(as_js_function(code)));
            }
    ("browser_evaluate".to_string(), Value::Object(map))
}

fn select_call(mut map: serde_json::Map<String, Value>) -> (String, Value) {
    promote_target(&mut map);
    if !map.contains_key("values")
        && let Some(v) = map.remove("value").or_else(|| map.remove("label")) {
            if let Some(s) = v.as_str() {
                map.insert("values".to_string(), json!([s]));
            } else if v.is_array() {
                map.insert("values".to_string(), v);
            }
        }
    ("browser_select_option".to_string(), Value::Object(map))
}

fn drag_call(mut map: serde_json::Map<String, Value>) -> (String, Value) {
    if !map.contains_key("startTarget")
        && let Some(v) = map.remove("startRef") {
            map.insert("startTarget".to_string(), v);
        }
    if !map.contains_key("endTarget")
        && let Some(v) = map.remove("endRef") {
            map.insert("endTarget".to_string(), v);
        }
    ("browser_drag".to_string(), Value::Object(map))
}

fn wait_call(mut map: serde_json::Map<String, Value>) -> (String, Value) {
    if let Some(ms) = map.remove("timeout_ms").and_then(|v| v.as_f64())
        && !map.contains_key("time")
            && !map.contains_key("text")
            && !map.contains_key("textGone")
        {
            let secs = (ms / 1000.0).clamp(0.1, 30.0);
            map.insert("time".to_string(), json!(secs));
        }
    map.remove("selector");
    ("browser_wait_for".to_string(), Value::Object(map))
}

/// `ref` ve `selector` adlarını Playwright'ın `target` alanına taşır.
fn promote_target(m: &mut serde_json::Map<String, Value>) {
    if !m.contains_key("target") {
        if let Some(v) = m.remove("ref").or_else(|| m.remove("selector")) {
            m.insert("target".to_string(), v);
        }
    } else {
        m.remove("ref");
        m.remove("selector");
    }
}

/// Sekme açma, seçme, kapatma ve listeleme tek `browser_tabs` aracına gider.
fn tab_call(tool: &str, mut map: serde_json::Map<String, Value>) -> (String, Value) {
    match tool {
    "browser_new_tab" => {
        let mut out = serde_json::Map::new();
        out.insert("action".to_string(), json!("new"));
        if let Some(url) = map.get("url").cloned() {
            out.insert("url".to_string(), url);
        }
        ("browser_tabs".to_string(), Value::Object(out))
    }
    "browser_switch_tab" => {
        let mut out = serde_json::Map::new();
        out.insert("action".to_string(), json!("select"));
        if let Some(idx) = map.get("index").or_else(|| map.get("id")).cloned() {
            out.insert("index".to_string(), idx);
        }
        ("browser_tabs".to_string(), Value::Object(out))
    }
    "browser_close_tab" => {
        let mut out = serde_json::Map::new();
        out.insert("action".to_string(), json!("close"));
        if let Some(idx) = map.get("index").or_else(|| map.get("id")).cloned() {
            out.insert("index".to_string(), idx);
        }
        ("browser_tabs".to_string(), Value::Object(out))
    }
        _ => {
            if !map.contains_key("action") {
                map.insert("action".to_string(), json!("list"));
            }
            ("browser_tabs".to_string(), Value::Object(map))
        }
    }
}

/// Öğe belirtilmeden yalnız nokta verilen tıklama fare tıklamasıdır.
fn click_call(mut map: serde_json::Map<String, Value>) -> (String, Value) {
    promote_target(&mut map);
    let has_target = map
        .get("target")
        .and_then(|v| v.as_str())
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    let xy = map
        .get("x")
        .and_then(|v| v.as_f64())
        .zip(map.get("y").and_then(|v| v.as_f64()));
    if !has_target
        && let Some((x, y)) = xy {
            return (
                "browser_mouse_click_xy".to_string(),
                json!({ "x": x, "y": y }),
            );
        }
    map.remove("x");
    map.remove("y");
    if let Some(txt) = map.remove("text")
        && !map.contains_key("element") {
            map.insert("element".to_string(), txt);
        }
    ("browser_click".to_string(), Value::Object(map))
}

/// Eksik alan türünü ve adını tamamlar.
fn fill_form_call(mut map: serde_json::Map<String, Value>) -> (String, Value) {
    if let Some(arr) = map.get_mut("fields").and_then(|v| v.as_array_mut()) {
        for item in arr.iter_mut() {
            if let Some(obj) = item.as_object_mut() {
                promote_target(obj);
                // Alan türü listede yoksa ("number", "date") metin kutusu gibi doldurulur.
                let known = ["textbox", "checkbox", "radio", "combobox", "slider"];
                if !obj.get("type").and_then(Value::as_str).is_some_and(|t| known.contains(&t)) {
                    obj.insert("type".to_string(), json!("textbox"));
                }
                // `name` yalnız açıklamadır ama zorunludur.
                if !obj.contains_key("name")
                    && let Some(target) = obj.get("target").cloned()
                {
                    obj.insert("name".to_string(), target);
                }
            }
        }
    }
    ("browser_fill_form".to_string(), Value::Object(map))
}

/// Kaydırma isteği fare tekerleğine çevrilir.
fn wheel_call(map: &serde_json::Map<String, Value>) -> (String, Value) {
    let dy = map
        .get("deltaY")
        .or_else(|| map.get("delta_y"))
        .or_else(|| map.get("y"))
        .and_then(|v| v.as_f64())
        .unwrap_or(600.0);
    let dx = map
        .get("deltaX")
        .or_else(|| map.get("delta_x"))
        .or_else(|| map.get("x"))
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    (
        "browser_mouse_wheel".to_string(),
        json!({ "deltaX": dx, "deltaY": dy }),
    )
}

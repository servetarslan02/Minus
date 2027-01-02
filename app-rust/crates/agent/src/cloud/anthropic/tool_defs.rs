//! Araç tanımlarının çevrilmesi.

use super::*;

/// Araç tanımlarını ve seçimini isteğe ekler.
pub(super) fn convert_tools(req: &mut Value, payload: &Value) {
    if let Some(tools) = payload.get("tools").and_then(|v| v.as_array()) {
        let anth_tools: Vec<Value> = tools
            .iter()
            .filter_map(|t| {
                let f = t.get("function")?;
                Some(json!({
                    "name": f.get("name")?.as_str()?,
                    "description": f.get("description").and_then(|v| v.as_str()).unwrap_or(""),
                    "input_schema": f.get("parameters").cloned().unwrap_or_else(|| json!({ "type": "object", "properties": {} }))
                }))
            })
            .collect();
        if !anth_tools.is_empty() {
            req["tools"] = Value::Array(anth_tools);
            if payload["tool_choice"] == "none" {
                req["tool_choice"] = json!({ "type": "none" });
            }
        }
    }
}

//! Araç şemalarını modele verilecek kadar kısaltır.

use super::*;

pub(super) const TOOL_DESC_MAX_CHARS: usize = 180;

pub(super) const PARAM_DESC_MAX_CHARS: usize = 90;

pub(super) fn trim_schema_text(text: &str, max_chars: usize) -> String {
    let normalized = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if normalized.chars().count() <= max_chars {
        return normalized;
    }
    let cut: String = normalized.chars().take(max_chars).collect();
    let sentence_cut = cut.rfind(". ").or_else(|| cut.rfind("; "));
    if let Some(pos) = sentence_cut
        && pos > cut.len() / 2 {
            return cut[..=pos].to_string();
        }
    if let Some(space) = cut.rfind(' ')
        && space > cut.len() / 2 {
            return format!("{}…", &cut[..space]);
        }
    format!("{cut}…")
}

pub(super) fn compact_schema_node(node: Value) -> Value {
    match node {
        Value::Array(arr) => Value::Array(arr.into_iter().map(compact_schema_node).collect()),
        Value::Object(map) => {
            let mut out = serde_json::Map::with_capacity(map.len());
            for (k, v) in map {
                if k == "default" && v.is_null() {
                    continue;
                }
                if matches!(k.as_str(), "title" | "examples") && !v.is_object() {
                    continue;
                }
                // `additionalProperties: false` katı şema kısıtlamasıdır, korunmalıdır;
                // yalnızca varsayılan olan `additionalProperties: true` atılır.
                if k == "additionalProperties" && v == Value::Bool(true) {
                    continue;
                }
                if k == "description"
                    && let Some(s) = v.as_str() {
                        out.insert(k, Value::String(trim_schema_text(s, PARAM_DESC_MAX_CHARS)));
                        continue;
                    }
                out.insert(k, compact_schema_node(v));
            }
            if let Some(Value::Array(any_of)) = out.get("anyOf").cloned() {
                let filtered: Vec<Value> = any_of
                    .into_iter()
                    .filter(|s| s != &json!({"type": "null"}))
                    .collect();
                if filtered.len() == 1 {
                    if let Some(Value::Object(single)) = filtered.into_iter().next() {
                        out.remove("anyOf");
                        for (sk, sv) in single {
                            out.entry(sk).or_insert(sv);
                        }
                    }
                } else if !filtered.is_empty() {
                    out.insert("anyOf".to_string(), Value::Array(filtered));
                }
            }
            Value::Object(out)
        }
        other => other,
    }
}

/// `tools/list` çıktısındaki gereksiz şema meta verilerini atar ve uzun açıklamaları kısaltır.
/// Araç adı, parametre adları, tipler, `enum`, `required` ve `additionalProperties: false` alanları korunur.
pub fn compact_mcp_tools(tools: Vec<Value>) -> Vec<Value> {
    tools
        .into_iter()
        .map(|mut tool| {
            if let Some(obj) = tool.as_object_mut() {
                for noisy in ["outputSchema", "annotations", "_meta", "title"] {
                    obj.remove(noisy);
                }
                if let Some(desc) = obj.get("description").and_then(|v| v.as_str()) {
                    obj.insert(
                        "description".to_string(),
                        Value::String(trim_schema_text(desc, TOOL_DESC_MAX_CHARS)),
                    );
                }
                if let Some(schema) = obj.remove("inputSchema") {
                    let mut compacted = compact_schema_node(schema);
                    if let Some(s_obj) = compacted.as_object_mut() {
                        s_obj.remove("$schema");
                    }
                    obj.insert("inputSchema".to_string(), compacted);
                }
            }
            tool
        })
        .collect()
}

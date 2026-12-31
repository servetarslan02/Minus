use crate::web_search;
use serde_json::{json, Value};
use std::{fs, path::Path};

pub fn load_unity_tools(root: &Path, data_dir: &Path) -> Value {
    let p1 = data_dir.join("veri").join("unity_araclar.json");
    let p2 = root.join("veri").join("unity_araclar.json");
    let target = if p1.exists() { p1 } else { p2 };
    fs::read_to_string(&target)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .unwrap_or_else(|| json!([]))
}

/// Durum gerektirmeyen araçlar: beceri arama ve web araması.
pub fn dispatch_builtin_tool(
    skills_dir: &Path,
    name: &str,
    args: &Value,
) -> Result<Value, String> {
    match name.trim() {
        "search_skills" => {
            let query = minus_memory::normalize_tr_lower(
                args.get("query")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim(),
            );
            let limit = args
                .get("limit")
                .and_then(|v| v.as_u64())
                .unwrap_or(10)
                .clamp(1, 25) as usize;
            let all = minus_memory::list_skills(skills_dir);
            let mut matched: Vec<Value> = Vec::new();
            let mut total_matches = 0usize;
            for s in all {
                let n = s.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let desc = s.get("description").and_then(|v| v.as_str()).unwrap_or("");
                let content = s.get("content").and_then(|v| v.as_str()).unwrap_or("");
                let n_low = minus_memory::normalize_tr_lower(n);
                let desc_low = minus_memory::normalize_tr_lower(desc);
                let c_low = minus_memory::normalize_tr_lower(content);
                if !query.is_empty()
                    && !n_low.contains(&query)
                    && !desc_low.contains(&query)
                    && !c_low.contains(&query)
                {
                    continue;
                }
                total_matches += 1;
                if matched.len() >= limit {
                    continue;
                }
                let snippet: String = if !desc.is_empty() {
                    desc.chars().take(200).collect()
                } else {
                    content
                        .lines()
                        .map(str::trim)
                        .filter(|l| !l.is_empty() && *l != "---")
                        .take(2)
                        .collect::<Vec<_>>()
                        .join(" ")
                        .chars()
                        .take(200)
                        .collect()
                };
                matched.push(json!({
                    "name": n,
                    "description": desc,
                    "bytes": content.len(),
                    "snippet": snippet
                }));
            }
            Ok(json!({
                "skills": matched,
                "total_matches": total_matches,
                "hint": "Tam beceri içeriği için read_skill aracını kullanın."
            }))
        }
        "web_search" => {
            let query = args
                .get("query")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let raw_max = args.get("max_results").and_then(|v| v.as_u64()).unwrap_or(5);
            let max_results = clamp_web_search_max_results(raw_max);
            let results = web_search::search_ddg(query, max_results)?;
            Ok(json!({ "query": query, "results": results }))
        }
        _ => Err(format!("Unknown built-in tool: {name}")),
    }
}

pub fn clamp_web_search_max_results(raw: u64) -> usize {
    (raw.min(usize::MAX as u64) as usize).clamp(1, 20)
}

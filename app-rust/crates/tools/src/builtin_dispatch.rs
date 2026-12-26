use crate::{bridge, read_text_file_safe, search_tools_with_root, web_search};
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

/// `mcp_server.py` / `kopru.py` yerleşik araç yönlendiricisi (sıfır Python).
/// Desteklenen araçlar: `arac_bul`, `arac_yukle`, `arac_listele`, `beceri_ara`, `beceri_oku`, `web_search`.
pub fn dispatch_builtin_tool(
    root: &Path,
    arac_index_db: &Path,
    skills_dir: &Path,
    name: &str,
    args: &Value,
) -> Result<Value, String> {
    match name {
        "arac_bul" => {
            let sorgu = args
                .get("sorgu")
                .or_else(|| args.get("query"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            Ok(search_tools_with_root(arac_index_db, Some(root), "", sorgu))
        }
        "arac_listele" => {
            let ns = args.get("ns").and_then(|v| v.as_str()).unwrap_or("");
            Ok(search_tools_with_root(arac_index_db, Some(root), ns, ""))
        }
        "arac_yukle" => {
            let arac = args
                .get("arac")
                .or_else(|| args.get("name"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            bridge::get_tool_schema(arac_index_db, arac)
                .ok_or_else(|| format!("Araç bulunamadı: {arac}"))
        }
        "beceri_ara" => {
            let sorgu = args
                .get("sorgu")
                .or_else(|| args.get("query"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_lowercase();
            let all = minus_memory::list_skills(skills_dir);
            let filtered: Vec<Value> = all
                .into_iter()
                .filter(|s| {
                    if sorgu.is_empty() {
                        return true;
                    }
                    let n = s.get("name").and_then(|v| v.as_str()).unwrap_or("").to_lowercase();
                    let c = s.get("content").and_then(|v| v.as_str()).unwrap_or("").to_lowercase();
                    n.contains(&sorgu) || c.contains(&sorgu)
                })
                .collect();
            Ok(json!({ "skills": filtered }))
        }
        "beceri_oku" => {
            let ad = args.get("ad").and_then(|v| v.as_str()).unwrap_or("");
            let ek = args.get("ek").and_then(|v| v.as_str()).unwrap_or("");
            let rel = if ek.is_empty() {
                format!("{ad}/SKILL.md")
            } else {
                format!("{ad}/{ek}")
            };
            let content = read_text_file_safe(skills_dir, &rel)?;
            Ok(json!({ "name": ad, "file": rel, "content": content }))
        }
        "web_search" => {
            let query = args
                .get("query")
                .or_else(|| args.get("sorgu"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let max_results = args.get("max_results").and_then(|v| v.as_u64()).unwrap_or(5) as usize;
            let results = web_search::search_ddg(query, max_results)?;
            Ok(json!({ "query": query, "results": results }))
        }
        _ => Err(format!("Bilinmeyen yerleşik araç: {name}")),
    }
}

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

/// Canonical Turkish -> English tool name resolver (Dual-Alias Layer).
/// Every legacy Turkish tool name resolves deterministically to its canonical English name,
/// while English names pass through unchanged.
pub fn canonical_tool_name(name: &str) -> &str {
    match name {
        // Core file & directory tools
        "dosya_oku" => "read_file",
        "dosya_duzenle" => "edit_file",
        "dosya_yaz" => "write_file",
        "dosya_ara" => "search_files",
        "dizin_listele" => "list_directory",
        // Browser & desktop control
        "tarayici_kontrol" => "browser_control",
        "tarayici_ac" => "open_browser",
        "masaustu_kontrol" => "desktop_control",
        "ekran_ayar" => "screen_config",
        // Memory & knowledge graph
        "hafiza_ara" => "memory_search",
        "hafiza_ekle" => "memory_add",
        "hafiza_gecici_ekle" => "memory_add_temp",
        "hafiza_guncelle" => "memory_update",
        "hafiza_arsivle" => "memory_archive",
        "hafiza_baglam" => "memory_context",
        "hafiza_durum" => "memory_status",
        "hafiza_konsolide_et" => "memory_consolidate",
        "hafiza_graf_ara" => "memory_graph_query",
        "hafiza_graf_ekle" => "memory_graph_add",
        // Tool & skill registry
        "arac_bul" => "find_tool",
        "arac_listele" => "list_tools",
        "arac_yukle" => "load_tool",
        "arac_cagri" => "call_tool",
        "uzman_arac_cagir" => "call_expert_tool",
        "beceri_ara" => "search_skills",
        "beceri_oku" => "read_skill",
        "beceri_olustur" => "create_skill",
        // Todos & notes
        "todo_yonet" | "todo" => "manage_todos",
        "todo_listele" => "list_todos",
        "not_oku" => "note_read",
        "not_yaz" => "note_write",
        "not_listele" => "notes_list",
        "not_ara" => "note_search",
        "sohbet_ara" => "session_search",
        // Project intelligence & expert bridges
        "proje_analiz" => "analyze_project",
        "ast_ara" => "ast_search",
        "sculta_cagir" => "call_sculta",
        "unity_araclar" => "unity_tools",
        "unity_cagir" => "call_unity",
        "mcp_listele" => "list_mcp",
        "mcp_cagir" => "call_mcp",
        other => other,
    }
}

/// Canonical Turkish -> English tool namespace resolver.
pub fn canonical_namespace(ns: &str) -> &str {
    match ns {
        "cekirdek" => "core",
        "hafiza" => "memory",
        "notlar" => "notes",
        "dokuman" => "docs",
        "arayuz" => "ui",
        other => other,
    }
}

/// Built-in tool dispatcher (zero Python).
/// Canonical tools: `find_tool`, `load_tool`, `list_tools`, `search_skills`, `read_skill`, `web_search`.
/// Legacy Turkish aliases are resolved automatically via `canonical_tool_name`.
pub fn dispatch_builtin_tool(
    root: &Path,
    arac_index_db: &Path,
    skills_dir: &Path,
    name: &str,
    args: &Value,
) -> Result<Value, String> {
    let canonical = canonical_tool_name(name);
    match canonical {
        "find_tool" => {
            let query = args
                .get("query")
                .or_else(|| args.get("sorgu"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            Ok(search_tools_with_root(arac_index_db, Some(root), "", query))
        }
        "list_tools" => {
            let ns = args.get("ns").and_then(|v| v.as_str()).unwrap_or("");
            Ok(search_tools_with_root(arac_index_db, Some(root), ns, ""))
        }
        "load_tool" => {
            let tool = args
                .get("name")
                .or_else(|| args.get("tool"))
                .or_else(|| args.get("arac"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            bridge::get_tool_schema(arac_index_db, tool)
                .or_else(|| bridge::get_tool_schema(arac_index_db, canonical_tool_name(tool)))
                .ok_or_else(|| format!("Tool not found: {tool}"))
        }
        "search_skills" => {
            let query = args
                .get("query")
                .or_else(|| args.get("sorgu"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_lowercase();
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
                let n_low = n.to_lowercase();
                let desc_low = desc.to_lowercase();
                let c_low = content.to_lowercase();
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
        "read_skill" => {
            let name_arg = args
                .get("name")
                .or_else(|| args.get("ad"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if !minus_memory::is_valid_skill_name(name_arg) {
                return Err("read_skill için geçerli tek segmentli beceri 'name' gerekli.".to_string());
            }
            let sub_file = args
                .get("file")
                .or_else(|| args.get("dosya"))
                .or_else(|| args.get("ek"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if sub_file.contains("..")
                || sub_file.contains('\0')
                || sub_file.contains(':')
                || sub_file.starts_with('/')
                || sub_file.starts_with('\\')
            {
                return Err("read_skill 'file' parametresi beceri klasörü dışına çıkamaz.".to_string());
            }
            let skill_root = skills_dir.join(name_arg);
            let root_meta = fs::symlink_metadata(&skill_root)
                .map_err(|_| format!("Beceri bulunamadı: {name_arg}"))?;
            if root_meta.file_type().is_symlink() || !root_meta.is_dir() {
                return Err("Symlink veya geçersiz beceri klasörü okunamaz.".to_string());
            }
            let rel_in_skill = if sub_file.is_empty() {
                "SKILL.md"
            } else {
                sub_file
            };
            let content = read_text_file_safe(&skill_root, rel_in_skill)?;
            let display_rel = format!("{name_arg}/{rel_in_skill}");
            Ok(json!({ "name": name_arg, "file": display_rel, "content": content }))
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
        _ => Err(format!("Unknown built-in tool: {name}")),
    }
}

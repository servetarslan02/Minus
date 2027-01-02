//! Yerleşik araçların modele giden şeması.

mod shell_tools;
mod file_tools;
mod outside_tools;
mod knowledge_tools;
mod work_tools;
use super::*;

pub(in super::super) fn builtin_agent_tools_schema() -> Value {
    // KV-Cache-Safe Fixed Core Tool Schema (21 core + 1 call_expert_tool gateway):
    // Remains 100% byte-identical across turns; expert tools run via gateway without schema bloat.
    let groups = [
        shell_tools::shell_tools(),
        file_tools::file_tools(),
        file_tools::discovery_tools(),
        outside_tools::outside_tools(),
        knowledge_tools::knowledge_tools(),
        work_tools::work_tools(),
    ];
    Value::Array(groups.into_iter().filter_map(|group| match group {
        Value::Array(tools) => Some(tools),
        _ => None,
    }).flatten().collect())
}

pub(in super::super) fn suggest_matching_skill(skills_dir: &Path, user_text: &str) -> Option<String> {
    minus_memory::suggest_skill(skills_dir, user_text)
}

use super::*;

pub(crate) fn add_memory(db: &Path, content: &str, category: &str, keywords: &str, importance: f64) -> Result<i64, String> {
    add_memory_scoped(db, content, category, keywords, importance, "")
}

pub(crate) fn list_memories(db: &Path, text: &str, category: &str, limit: usize) -> Vec<Value> {
    let needle = normalize_tr_lower(text);
    let mut items = list_memories_scoped(db, category, "", "active", usize::MAX);
    items.retain(|m| normalize_tr_lower(&format!("{} {}", m["content"], m["keywords"])).contains(&needle));
    items.truncate(limit);
    items
}

pub(crate) fn vector(values: &[f32]) -> QueryVector {
    QueryVector { model: "test".into(), values: values.to_vec() }
}

pub(crate) fn find(db: &Path, text: &str, workspace: &str, limit: usize) -> Vec<Value> {
    search_memories(db, &MemoryQuery { text, vector: None, category: "", workspace, limit, relevance: Relevance::Strict })
}

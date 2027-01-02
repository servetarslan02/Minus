use super::*;

pub(crate) fn upsert_memory_edge_scoped(db: &Path, subject: &str, predicate: &str, object: &str, confidence: f64, workspace: &str) -> Result<(i64, usize), String> {
    record_memory_edge(db, &EdgeInput { subject, predicate, object, confidence, workspace, valid_from: None, valid_until: None })
}

pub(crate) fn query_memory_edges_scoped(db: &Path, text: &str, history: bool, limit: usize, workspace: &str) -> Vec<Value> {
    find_memory_edges(db, &EdgeQuery { text, workspace, history, as_of: None, known_at: None, limit, relevance: Relevance::Loose }).unwrap()
}

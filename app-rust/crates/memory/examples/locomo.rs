//! Aramayı LoCoMo sorularıyla ölçer: `cargo run --release -p minus-memory --example locomo -- <klasör> [sonuç sayısı]`.
#![allow(clippy::unwrap_used)]
use minus_memory::*;
use serde_json::{json, Value};
fn floats(p: &str) -> Vec<Vec<f32>> {
    let b = std::fs::read(p).unwrap();
    b.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect::<Vec<_>>().chunks(1024).map(<[f32]>::to_vec).collect()
}
fn main() {
    let dir = std::env::args().nth(1).unwrap();
    let set: Value = serde_json::from_str(&std::fs::read_to_string(format!("{dir}/set.json")).unwrap()).unwrap();
    let (t, q) = (floats(&format!("{dir}/t.f32")), floats(&format!("{dir}/q.f32")));
    let model = "@cf/qwen/qwen3-embedding-0.6b".to_string();
    let (mut ti, mut qi, mut out, mut ms) = (0, 0, Vec::new(), Vec::new());
    for (n, s) in set.as_array().unwrap().iter().enumerate() {
        let db = std::path::PathBuf::from(format!("{dir}/k{n}.db"));
        let fresh = !db.exists();
        let mut ids: std::collections::HashMap<i64, Vec<String>> = Default::default();
        for d in s["docs"].as_array().unwrap() {
            let text = d[1].as_str().unwrap();
            let id = add_memory_scoped(&db, text, "genel", "", 0.7, "").unwrap();
            if fresh { set_memory_vector(&db, id, &QueryVector { model: model.clone(), values: t[ti].clone() }).unwrap(); }
            ids.entry(id).or_default().push(d[0].as_str().unwrap().into());
            ti += 1;
        }
        for x in s["qs"].as_array().unwrap() {
            let v = QueryVector { model: model.clone(), values: q[qi].clone() };
            qi += 1;
            let at = std::time::Instant::now();
            let hits = search_memories(&db, &MemoryQuery { text: x[0].as_str().unwrap(), vector: Some(&v), category: "", workspace: "", limit: std::env::args().nth(2).map_or(50, |v| v.parse().unwrap()), relevance: Relevance::Loose });
            ms.push(at.elapsed().as_secs_f64() * 1000.0);
            out.push(json!(hits.iter().map(|h| ids[&h["id"].as_i64().unwrap()].clone()).collect::<Vec<_>>()));
        }
    }
    ms.sort_by(f64::total_cmp);
    println!("arama ms: ortanca {:.2} p95 {:.2}", ms[ms.len() / 2], ms[ms.len() * 95 / 100]);
    std::fs::write(format!("{dir}/minus.json"), json!(out).to_string()).unwrap();
}

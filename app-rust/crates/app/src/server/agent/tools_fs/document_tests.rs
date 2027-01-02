use super::*;

#[test]
fn documents_are_read_and_searched_without_python() {
    let (state, dir) = crate::server::tests::make_test_state("belge_oku");
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../rag/testdata/rapor.pdf");
    fs::create_dir_all(dir.join("belgeler")).unwrap();
    let pdf = dir.join("belgeler").join("ığdır.pdf");
    fs::copy(sample, &pdf).unwrap();
    let run = |tool: &str, args: Value| execute_agent_tool(&state, tool, &args).combined;
    let read = run("read_file", json!({ "path": pdf }));
    assert!(read.contains("--- Sayfa 1 / ") && read.contains("İstanbul'daki ığdır ve şırnak"), "{read}");
    let found = run("search_files", json!({ "query": "Kazan", "path": dir.join("belgeler"), "ext": "pdf" }));
    assert!(found.contains("Kazan") && found.contains("ığdır.pdf"), "{found}");
    // Dosya değişince eski metin kalmaz.
    fs::write(&pdf, b"%PDF-1.7\nbozuk").unwrap();
    assert!(run("read_file", json!({ "path": pdf })).starts_with("Hata"));
    let word = dir.join("belgeler").join("a.docx");
    fs::write(&word, b"zip degil").unwrap();
    assert!(run("read_file", json!({ "path": word })).starts_with("Hata"));
    let _ = fs::remove_dir_all(&dir);
}

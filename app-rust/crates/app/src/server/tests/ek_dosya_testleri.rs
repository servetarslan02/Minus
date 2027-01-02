//! Sohbet kutusunda @ ile dosya arama.

use super::*;

#[tokio::test]
async fn at_search_finds_files_regardless_of_turkish_case() {
    let (state, root) = make_test_state("ek_dosya");
    for name in ["Ödev.docx", "IŞIK.md", "baska.txt"] {
        fs::write(state.paths.root.join(name), "x").unwrap();
    }
    for (query, file) in [("ödev", "Ödev.docx"), ("ışık", "IŞIK.md"), ("ÖDEV", "Ödev.docx")] {
        let query = Query(HashMap::from([("q".to_string(), query.to_string())]));
        let Json(found) = crate::v4::extras::api_workspace_files(State(state.clone()), query).await;
        assert_eq!(found["files"][0]["rel"], file, "{found}");
    }
    let _ = fs::remove_dir_all(root);
}

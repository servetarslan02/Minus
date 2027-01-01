//! Excel ve PowerPoint: sohbete ekleme ve tek dosyayı belge aramasına alma.

use super::*;

fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for part in bytes.chunks(3) {
        let bits = part.iter().fold(0u32, |bits, b| bits << 8 | u32::from(*b)) << (8 * (3 - part.len()));
        for i in 0..4 {
            out.push(if i <= part.len() { LETTERS[(bits >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

fn sample(name: &str) -> Vec<u8> {
    fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../rag/testdata").join(name)).unwrap()
}

#[tokio::test]
async fn office_files_reach_the_chat_and_the_library_as_text() {
    let (state, root) = make_test_state("ofis");
    let attach = async |name: &str, file: &str| {
        let body = json!({ "filename": name, "content_base64": format!("data:application/octet-stream;base64,{}", base64(&sample(file))) });
        crate::v4::extras::api_chat_extract_attachment(State(state.clone()), Json(body)).await.0
    };
    for (name, file, wanted) in [("Satış 2026.XLSX", "satis.xlsx", "Radyatör | Iğdır"), ("eski.xls", "satis.xls", "Radyatör | Iğdır"), ("sunum.pptx", "sunum.pptx", "garanti 5 yıl")] {
        let read = attach(name, file).await;
        assert!(read["ok"] == true && read["text"].as_str().unwrap().contains(wanted), "{name}: {read}");
    }
    assert!(attach("kilitli.xlsx", "parolali.xlsx").await["error"].as_str().unwrap().contains("parola"));

    minus_rag::save_embed_config(&state.paths.data_dir, &minus_rag::EmbedConfig { provider: "disabled".into(), ..Default::default() }).unwrap();
    for (name, file) in [("satis.xlsx", "satis.xlsx"), ("eski.ppt", "satis.xls")] {
        fs::write(state.paths.root.join(name), sample(file)).unwrap();
    }
    let add = async |name: &str| crate::v4::extras::api_rag_ingest_file(State(state.clone()), Json(json!({ "path": name }))).await.0;
    let added = add("satis.xlsx").await;
    assert!(added["ok"] == true && added["chunks_added"].as_u64().unwrap() > 0, "{added}");
    assert!(add("eski.ppt").await["error"].as_str().unwrap().contains(".pptx"));
    let hits = minus_rag::RagStore::new(&state.paths.data_dir).search_hybrid("ığdır radyatör", None, 3);
    assert!(hits[0].doc_path.ends_with("satis.xlsx"), "{hits:?}");
    let _ = fs::remove_dir_all(root);
}

//! Arayüzün izin verdiği büyüklükte dosya yüklenebilmeli.

use super::*;

#[tokio::test]
async fn a_file_above_the_general_body_limit_can_be_dropped() {
    use base64::Engine as _;
    let (state, root) = make_test_state("buyuk_yukleme");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, build_api_router(state)).await });
    let data = vec![7u8; 30 * 1024 * 1024];
    let body = json!({ "filename": "sahne.glb", "content_base64": base64::engine::general_purpose::STANDARD.encode(&data) });
    let response = Client::new().post(format!("{base}/api/upload-drop")).json(&body).send().await.unwrap();
    assert!(response.status().is_success(), "{}", response.status());
    let saved: Value = response.json().await.unwrap();
    assert_eq!(saved["ok"], true, "{saved}");
    // Öteki uçların sınırı değişmedi.
    let other = Client::new().post(format!("{base}/api/notes")).json(&json!({ "name": "a.md", "content": "x".repeat(37 * 1024 * 1024) })).send().await;
    assert!(other.is_err() || !other.unwrap().status().is_success());
    server.abort();
    let _ = fs::remove_dir_all(root);
}

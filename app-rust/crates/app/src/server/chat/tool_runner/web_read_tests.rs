use super::*;

fn page(content_type: &str, body: Vec<u8>) -> FetchedPage {
    FetchedPage { status: reqwest::StatusCode::OK, url: "https://ornek.test/a/b".into(), content_type: content_type.into(), body, truncated: false }
}

#[test]
fn a_long_turkish_page_reaches_the_model_whole() {
    let menu: String = (0..200).map(|i| format!("<li><a href='/k{i}'>Menü {i}</a></li>")).collect();
    let parts: String = (0..120).map(|i| format!("<h2>Bölüm {i}</h2><p>{}</p>", "Şirketin ölçüm sonuçları açıklandı; ayrıntılar aşağıda. ".repeat(8))).collect();
    let html = format!("<html><head><meta charset=windows-1254><title>Ölçüm</title></head><body><nav>{menu}</nav><article>{parts}<p>SON_SATIR &amp; imza</p></article></body></html>");
    let text = read_web_body(&page("text/html", encoding_rs::WINDOWS_1254.encode(&html).0.into_owned())).unwrap();
    assert!(!text.contains("Menü 5") && text.contains("Şirketin ölçüm") && text.contains("SON_SATIR & imza"));
    // Modele baş bölüm ve içindekiler gider, tamamı dosyada aranabilir.
    let (seen, file) = minus_agent::tool_output::fit_tool_output("web_fetch_content", "uzun_sayfa", &format!("HTTP 200 OK\n{text}"), 14_000);
    let file = file.unwrap();
    let saved = fs::read_to_string(&file).unwrap();
    let (no, name) = seen.lines().filter_map(|l| l.split_once(": Bölüm ")).nth(20).unwrap();
    assert_eq!(saved.lines().nth(no.parse::<usize>().unwrap() - 1), Some(format!("## Bölüm {name}").as_str()));
    assert!(saved.contains("SON_SATIR & imza"));
    let _ = fs::remove_file(file);
}

#[test]
fn binary_answers_are_refused_and_json_is_kept() {
    assert!(read_web_body(&page("image/png", vec![0x89, b'P', b'N', b'G', 0, 1, 2])).unwrap_err().contains("image/png"));
    assert_eq!(read_web_body(&page("application/json", b"{\"a\": 1}".to_vec())).unwrap(), "{\"a\": 1}");
    assert!(read_web_body(&page("application/pdf", b"%PDF-1.4 bozuk".to_vec())).is_err());
}

#[tokio::test]
async fn the_final_address_and_type_are_known_after_a_redirect() {
    use axum::{http::header, routing::get, Router};
    let app = Router::new()
        .route("/eski", get(|| async { (StatusCode::FOUND, [(header::LOCATION, "/yeni/sayfa")], "").into_response() }))
        .route("/yeni/sayfa", get(|| async { ([(header::CONTENT_TYPE, "text/html; charset=windows-1254")], "x").into_response() }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    let policy = minus_browser::WebAccessPolicy { blocked_domains: Vec::new(), allowed_domains: Vec::new(), max_bytes: 0, block_private_ips: false };
    let got = fetch_public_web_hop_by_hop(&format!("{base}/eski"), &policy).await.unwrap();
    assert_eq!((got.url, got.content_type.as_str()), (format!("{base}/yeni/sayfa"), "text/html; charset=windows-1254"));
}

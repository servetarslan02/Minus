use axum::response::{Html, IntoResponse};

/// Yeni sekmenin boş sayfası. Başlangıç ekranını arayüz çizer (`BrowserStart.jsx`); bu sayfa yalnızca sekmenin adresidir ve
/// ilk site yüklenirken Minus'un zemin renginde görünür.
const HOME_HTML: &str = r#"<!doctype html>
<html lang="tr">
<meta charset="utf-8">
<meta name="color-scheme" content="light dark">
<title>Yeni Sekme</title>
<style>html{background:#0a0b0d}@media (prefers-color-scheme:light){html{background:#f8f8f5}}</style>
</html>
"#;
const HOME_CSP: &str = "default-src 'none'; style-src 'unsafe-inline'; form-action 'none'; frame-ancestors 'none'; base-uri 'none'";

pub async fn api_browser_home_page() -> impl IntoResponse {
    (
        [
            (axum::http::header::CONTENT_SECURITY_POLICY, HOME_CSP),
            (axum::http::header::X_FRAME_OPTIONS, "DENY"),
            (axum::http::header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (axum::http::header::REFERRER_POLICY, "no-referrer"),
        ],
        Html(HOME_HTML),
    )
}

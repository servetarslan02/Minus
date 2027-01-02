//! Ana Minus arayüzünün gösterildiği web görünümü.

use super::*;

pub(super) fn build_main_view(
    window: &tao::window::Window,
    context: &mut wry::WebContext,
    url: &str,
    app_origin: &str,
    initial_focus_flag: std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> wry::Result<wry::WebView> {
    let nav_origin = app_origin.to_string();
    view_builder(context)
        .with_url(url)
        .with_background_color((24, 24, 28, 255))
        .with_devtools(is_devtools_enabled())
        .with_navigation_handler(move |nav_url| {
            if is_main_webview_nav_allowed(&nav_url, &nav_origin) {
                return true;
            }
            // Dış URL'lerin ana Minus arayüzünü ezmesini engelle; gömülü tarayıcı sekmesine yönlendir.
            if is_webview_url_allowed(&nav_url) {
                send_window_cmd(WindowCmd::BrowserNewTab(nav_url));
            }
            false
        })
        .with_new_window_req_handler(move |req_url, _features| {
            if !req_url.trim().is_empty() && is_webview_url_allowed(&req_url) {
                send_window_cmd(WindowCmd::BrowserNewTab(req_url));
            }
            wry::NewWindowResponse::Deny
        })
        .with_ipc_handler(|req| match req.body().as_str() {
            "theme:light" => drop(send_window_cmd(WindowCmd::SetTheme { light: true })),
            "theme:dark" => drop(send_window_cmd(WindowCmd::SetTheme { light: false })),
            _ => {}
        })
        .with_on_page_load_handler(move |ev, _| {
            if matches!(ev, wry::PageLoadEvent::Finished)
                && !initial_focus_flag.swap(true, std::sync::atomic::Ordering::SeqCst)
            {
                send_window_cmd(WindowCmd::FocusWindow);
            }
        })
        .build(window)
}

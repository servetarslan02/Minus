mod pc_use;
mod tabs;
pub use pc_use::{is_overlay, mark_click, show_pc_use, step_aside, PanelAsk};
pub use tabs::{
    default_home_url, is_home_url, native_browser_tabs_json, native_browser_url, native_browser_visible,
    send_window_cmd, WindowCmd,
};
use tabs::{
    first_tabs, is_main_minus_ui_url, load_saved_tabs_from_disk, set_native_browser_url,
    set_tab_loading_in_snapshot, set_tab_title_in_snapshot, sync_tabs_snapshot,
    update_tab_url_in_snapshot, window_proxy_store, NativeTab, COOKIE_CONSENT_AUTO_DISMISS_JS,
};

/// EXE'ye gömülü logoyu (build.rs, kaynak 1) Windows'un istediği boyda okur; ekran ölçeği ne olursa olsun net kalır.
fn exe_icon(
    metric: windows::Win32::UI::WindowsAndMessaging::SYSTEM_METRICS_INDEX,
) -> Option<tao::window::Icon> {
    use tao::platform::windows::IconExtWindows;
    // SAFETY: GetSystemMetrics yalnızca bir sayı döndürür, ön koşulu yoktur.
    let px = unsafe { windows::Win32::UI::WindowsAndMessaging::GetSystemMetrics(metric) };
    let px = u32::try_from(px).ok().filter(|p| *p > 0)?;
    tao::window::Icon::from_resource(1, Some(tao::dpi::PhysicalSize::new(px, px))).ok()
}

pub(crate) fn build_webview2_flags(enable_cdp: bool) -> String {
    let mut flags: Vec<&str> = Vec::with_capacity(14);
    if enable_cdp {
        flags.push("--remote-debugging-port=9222");
        flags.push("--remote-debugging-address=127.0.0.1");
    }
    flags.extend([
        "--renderer-process-limit=2",
        "--process-per-site",
        "--disable-extensions",
        "--disable-sync",
        "--disable-background-networking",
        "--disable-component-update",
        "--disable-default-apps",
        "--disable-breakpad",
        "--disable-domain-reliability",
        "--disable-spell-checking",
        "--disk-cache-size=16777216",
        "--media-cache-size=4194304",
        "--disable-features=BackForwardCache,Translate,OptimizationHints,MediaRouter,msWebOOUI,msPdfOOUI,CalculateNativeWinOcclusion,AutofillServerCommunication,DialMediaRouteProvider,InterestFeedContentSuggestions,Spellcheck",
        "--js-flags=\"--max-old-space-size=1536\"",
    ]);
    flags.join(" ")
}

pub fn apply_webview2_memory_flags() {
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| {
        // Release derlemede CDP (:9222) güvenlik nedeniyle varsayılan kapalıdır;
        // yalnızca debug derlemede veya açık `MINUS_ENABLE_CDP=1` opt-in ile açılır.
        if std::env::var_os("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").is_none() {
            let enable_cdp = cfg!(debug_assertions)
                || std::env::var("MINUS_ENABLE_CDP").ok().as_deref() == Some("1");
            let flags = build_webview2_flags(enable_cdp);
            unsafe {
                std::env::set_var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", flags);
            }
        }
    });
}

pub(crate) fn url_origin_key(raw: &str) -> Option<String> {
    let u = reqwest::Url::parse(raw.trim()).ok()?;
    let scheme = u.scheme();
    if !matches!(scheme, "http" | "https") {
        return None;
    }
    let host = u.host_str()?.to_ascii_lowercase();
    let port = u.port_or_known_default()?;
    Some(format!("{scheme}://{host}:{port}"))
}

pub(crate) fn can_eval_on_tab(
    tab_id: u32,
    tab_url: &str,
    req_tab_id: Option<u32>,
    expected_origin: Option<&str>,
) -> bool {
    // Fail-closed: tab_id ve expected_origin zorunlu; tehlikeli/korumalı URL'lerde JS çalıştırılmaz
    let (Some(wanted_id), Some(exp)) = (req_tab_id, expected_origin) else {
        return false;
    };
    if wanted_id != tab_id || is_main_minus_ui_url(tab_url) || !is_webview_url_allowed(tab_url) {
        return false;
    }
    let Some(exp_key) = url_origin_key(exp) else {
        return false;
    };
    let Some(actual_key) = url_origin_key(tab_url) else {
        return false;
    };
    exp_key == actual_key
}

const MAX_NATIVE_TABS: usize = 12;

/// Pencerenin kalıcı dosyaları: WebView profilleri ve açık sekmeler.
fn store_dir() -> std::path::PathBuf {
    minus_core::AppPaths::from_env().data_dir.join("veri")
}

pub(crate) fn is_webview_url_allowed(raw: &str) -> bool {
    minus_browser::is_safe_browser_navigation_url(raw).is_ok()
}

pub(crate) fn is_devtools_enabled() -> bool {
    cfg!(debug_assertions) || std::env::var("MINUS_ENABLE_CDP").ok().as_deref() == Some("1")
}

pub(crate) fn extract_app_origin(url: &str) -> String {
    let low = url.trim().to_ascii_lowercase();
    if let Some(scheme_end) = low.find("://") {
        let rest = &low[scheme_end + 3..];
        let host_port = rest.split(['/', '?', '#']).next().unwrap_or("");
        format!("{}{}", &low[..scheme_end + 3], host_port)
    } else {
        String::new()
    }
}

pub(crate) fn is_main_webview_nav_allowed(nav_url: &str, nav_origin: &str) -> bool {
    let low = nav_url.trim().to_ascii_lowercase();
    if low == "about:blank" {
        return true;
    }
    if let Some(blob_inner) = low.strip_prefix("blob:") {
        return is_same_app_origin(blob_inner, nav_origin);
    }
    is_same_app_origin(nav_url, nav_origin)
}

pub(crate) fn is_same_app_origin(nav_url: &str, app_origin: &str) -> bool {
    if app_origin.is_empty() {
        return false;
    }
    let low = nav_url.trim().to_ascii_lowercase();
    let origin = app_origin.trim().to_ascii_lowercase();
    if !low.starts_with(&origin) {
        return false;
    }
    matches!(
        low.as_bytes().get(origin.len()),
        None | Some(b'/') | Some(b'?') | Some(b'#')
    )
}

/// Bütün sekmelerin ortak görünümü.
#[derive(Clone, Copy)]
struct Look {
    rect: wry::Rect,
    light: bool,
    zoom: u32,
}

impl Look {
    fn theme(self) -> wry::Theme {
        if self.light { wry::Theme::Light } else { wry::Theme::Dark }
    }
    /// Sayfa çizilene kadar görünen renk; arayüzün sayfa zeminiyle aynıdır.
    fn background(self) -> wry::RGBA {
        if self.light { (248, 248, 245, 255) } else { (10, 11, 13, 255) }
    }
}

/// Yalnız etkin sekmeyi gösterir. Başlangıç sayfası gizli kalır, çünkü onu arayüz çizer.
fn show_active_tab(tabs: &[NativeTab], active_id: u32, visible: bool, rect: wry::Rect) {
    for tab in tabs {
        let show = visible && tab.id == active_id && !is_home_url(&tab.url);
        if show {
            let _ = tab.webview.set_bounds(rect);
        }
        let _ = tab.webview.set_visible(show);
    }
}

fn build_child_tab(
    window: &tao::window::Window,
    web_context: &mut wry::WebContext,
    id: u32,
    url: &str,
    visible: bool,
    look: Look,
) -> Option<NativeTab> {
    use wry::WebViewBuilderExtWindows;
    let home_url = default_home_url();
    let clean_url = if url.trim().is_empty() || !is_webview_url_allowed(url) {
        home_url.as_str()
    } else {
        url.trim()
    };
    let wv = wry::WebViewBuilder::new_with_web_context(web_context)
        .with_url(clean_url)
        .with_bounds(look.rect)
        .with_visible(visible && !is_home_url(clean_url))
        .with_theme(look.theme())
        .with_background_color(look.background())
        .with_devtools(is_devtools_enabled())
        .with_initialization_script(COOKIE_CONSENT_AUTO_DISMISS_JS)
        .with_navigation_handler(move |nav_url| {
            if !is_webview_url_allowed(&nav_url) {
                return false;
            }
            set_tab_loading_in_snapshot(id, true);
            update_tab_url_in_snapshot(id, &nav_url);
            send_window_cmd(WindowCmd::TabNavigated { id, url: nav_url });
            true
        })
        .with_on_page_load_handler(move |ev, nav_url| {
            match ev {
                wry::PageLoadEvent::Started => set_tab_loading_in_snapshot(id, true),
                wry::PageLoadEvent::Finished => {
                    set_tab_loading_in_snapshot(id, false);
                    update_tab_url_in_snapshot(id, &nav_url);
                }
            }
        })
        .with_document_title_changed_handler(move |title| set_tab_title_in_snapshot(id, &title))
        .with_new_window_req_handler(|req_url, _features| {
            if !req_url.trim().is_empty() && is_webview_url_allowed(&req_url) {
                send_window_cmd(WindowCmd::BrowserNewTab(req_url));
            }
            wry::NewWindowResponse::Deny
        })
        .build_as_child(window)
        .ok()?;
    if look.zoom != 100 {
        let _ = wv.zoom(f64::from(look.zoom) / 100.0);
    }
    Some(NativeTab {
        id,
        url: clean_url.to_string(),
        webview: wv,
    })
}

/// Kayıtlı sekmeleri ve varsa `requested` sayfasını açar; etkin sekmenin numarasını döner.
fn open_first_tabs(
    window: &tao::window::Window,
    web_context: &mut wry::WebContext,
    tabs: &mut Vec<NativeTab>,
    next_id: &mut u32,
    visible: bool,
    look: Look,
    requested: Option<&str>,
) -> u32 {
    let (active_idx, urls) = first_tabs(load_saved_tabs_from_disk(), requested, native_browser_url(), MAX_NATIVE_TABS);
    let mut active = 0;
    for (idx, url) in urls.iter().enumerate() {
        let id = *next_id;
        *next_id += 1;
        if let Some(tab) = build_child_tab(window, web_context, id, url, visible && idx == active_idx, look) {
            if idx == active_idx {
                active = id;
            }
            tabs.push(tab);
        }
    }
    if active == 0
        && let Some(first) = tabs.first()
    {
        active = first.id;
        show_active_tab(tabs, active, visible, look.rect);
    }
    if !tabs.is_empty() {
        sync_tabs_snapshot(active, tabs);
    }
    active
}

fn bring_window_to_front(window: &tao::window::Window, webview: &wry::WebView) {
    window.set_minimized(false);
    window.set_visible(true);
    window.set_maximized(true);
    window.set_always_on_top(true);
    window.set_focus();
    window.set_always_on_top(false);
    let _ = webview.focus();
}

/// Dışarıdan gelen kapatma isteği (`taskkill`, kurulum programı) tao'nun gizli ileti penceresini de kapatır; döngü o
/// zaman hiç çıkmaz ve süreç arkada asılı kalır. Kapanış bittiği hâlde döngü sürüyorsa süreci bitirir.
fn exit_if_loop_stalls() {
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_secs(3));
        std::process::exit(0);
    });
}

pub fn run_window(url: String) -> Result<(), Box<dyn std::error::Error>> {
    use wry::WebViewExtWindows;
    use tao::platform::windows::{WindowBuilderExtWindows, WindowExtWindows};
    use windows::Win32::UI::WindowsAndMessaging::{SM_CXICON, SM_CXSMICON};

    let event_loop = tao::event_loop::EventLoopBuilder::<WindowCmd>::with_user_event().build();
    if let Ok(mut g) = window_proxy_store().lock() {
        *g = Some(event_loop.create_proxy());
    }

    let window = tao::window::WindowBuilder::new()
        .with_title(crate::desktop::WINDOW_TITLE)
        .with_window_icon(exe_icon(SM_CXSMICON))
        .with_taskbar_icon(exe_icon(SM_CXICON))
        .with_inner_size(tao::dpi::LogicalSize::new(1240.0, 760.0))
        .with_min_inner_size(tao::dpi::LogicalSize::new(820.0, 520.0))
        .with_maximized(true)
        .with_visible(false)
        .with_focused(true)
        .build(&event_loop)?;

    let mut web_context = wry::WebContext::new(Some(store_dir().join("webview2-profile")));
    let mut browser_web_context =
        wry::WebContext::new(Some(store_dir().join("webview2-browser-profile")));
    let initial_focus_done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let initial_focus_flag = initial_focus_done.clone();

    let app_origin = extract_app_origin(&url);
    let nav_origin = app_origin.clone();
    let webview = wry::WebViewBuilder::new_with_web_context(&mut web_context)
        .with_url(&url)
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
        .build(&window)?;

    let mut browser_tabs: Vec<NativeTab> = Vec::new();
    let mut active_tab_id: u32 = 0;
    let mut next_tab_id: u32 = 1;
    let mut is_browser_visible = false;
    let mut pc_panel: Option<pc_use::PcPanel> = None;
    let mut look = Look {
        rect: wry::Rect {
            position: wry::dpi::Position::Physical(wry::dpi::PhysicalPosition::new(640, 84)),
            size: wry::dpi::Size::Physical(wry::dpi::PhysicalSize::new(580, 680)),
        },
        light: false,
        zoom: 100,
    };

    let apply_bounds =
        |_w: &tao::window::Window, wv: &wry::WebView, size: tao::dpi::PhysicalSize<u32>| {
            let _ = wv.set_bounds(wry::Rect {
                position: wry::dpi::Position::Physical(wry::dpi::PhysicalPosition::new(0, 0)),
                size: wry::dpi::Size::Physical(wry::dpi::PhysicalSize::new(
                    size.width,
                    size.height,
                )),
            });
        };

    apply_bounds(&window, &webview, window.inner_size());
    // Sayfa yüklenene kadar pencereyi gizli tut (boş/flaş açılışı önle); 1.2 sn güvenlik zaman aşımı.
    let fallback_flag = initial_focus_done.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(1200));
        if !fallback_flag.swap(true, std::sync::atomic::Ordering::SeqCst) {
            send_window_cmd(WindowCmd::FocusWindow);
        }
    });

    let main_hwnd = windows::Win32::Foundation::HWND(window.hwnd() as *mut _);
    event_loop.run(move |event, target, control_flow| {
        *control_flow = tao::event_loop::ControlFlow::Wait;
        match event {
            // Canlı panelin kendi pencere olayları Minus'un penceresini etkilemez.
            tao::event::Event::WindowEvent { window_id, event, .. } if pc_panel.as_ref().is_some_and(|p| p.is(window_id)) => {
                if matches!(event, tao::event::WindowEvent::CloseRequested) {
                    pc_panel = None;
                }
            }
            tao::event::Event::WindowEvent {
                event: tao::event::WindowEvent::CloseRequested,
                ..
            } => {
                pc_panel = None;
                if let Ok(mut g) = window_proxy_store().lock() {
                    *g = None;
                }
                // Süreçler kapanırken donmuş bir pencere görünmesin.
                window.set_visible(false);
                crate::server::shutdown_all_processes();
                exit_if_loop_stalls();
                *control_flow = tao::event_loop::ControlFlow::Exit;
            }
            tao::event::Event::LoopDestroyed => {
                if let Ok(mut g) = window_proxy_store().lock() {
                    *g = None;
                }
                crate::server::shutdown_all_processes();
            }
            tao::event::Event::WindowEvent {
                event: tao::event::WindowEvent::Resized(size),
                ..
            } => {
                apply_bounds(&window, &webview, size);
            }
            tao::event::Event::WindowEvent {
                event: tao::event::WindowEvent::ScaleFactorChanged { .. },
                ..
            } => {
                apply_bounds(&window, &webview, window.inner_size());
            }
            tao::event::Event::UserEvent(cmd) => match cmd {
                WindowCmd::SetBrowserLayout {
                    visible,
                    x,
                    y,
                    width,
                    height,
                } => {
                    is_browser_visible = visible;
                    if visible && width > 20 && height > 20 {
                        look.rect = wry::Rect {
                            position: wry::dpi::Position::Physical(
                                wry::dpi::PhysicalPosition::new(x, y),
                            ),
                            size: wry::dpi::Size::Physical(wry::dpi::PhysicalSize::new(
                                width, height,
                            )),
                        };
                    }
                    if visible && browser_tabs.is_empty() && width > 20 && height > 20 {
                        active_tab_id = open_first_tabs(&window, &mut browser_web_context, &mut browser_tabs, &mut next_tab_id, true, look, None);
                    } else {
                        show_active_tab(&browser_tabs, active_tab_id, visible, look.rect);
                    }
                }
                // Kayıtlı sekmeler panel açılınca yüklenir. Ondan önce gelen sayfa onların yanına eklenir; yoksa ya onların
                // üstüne yazılır ya da hiç açılmazdı.
                WindowCmd::BrowserNewTab(url) | WindowCmd::BrowserNavigate(url) if browser_tabs.is_empty() => {
                    let url = if url.trim().is_empty() { default_home_url() } else { url };
                    if is_webview_url_allowed(&url) {
                        active_tab_id =
                            open_first_tabs(&window, &mut browser_web_context, &mut browser_tabs, &mut next_tab_id, is_browser_visible, look, Some(&url));
                    }
                }
                WindowCmd::BrowserNewTab(target_url) => {
                    let id = next_tab_id;
                    next_tab_id += 1;
                    if let Some(tab) = build_child_tab(
                        &window,
                        &mut browser_web_context,
                        id,
                        &target_url,
                        is_browser_visible,
                        look,
                    ) {
                        while browser_tabs.len() >= MAX_NATIVE_TABS {
                            let evict_idx = browser_tabs
                                .iter()
                                .position(|t| t.id != active_tab_id)
                                .unwrap_or(0);
                            let evicted = browser_tabs.remove(evict_idx);
                            let _ = evicted.webview.set_visible(false);
                            drop(evicted);
                        }
                        for existing in &browser_tabs {
                            let _ = existing.webview.set_visible(false);
                        }
                        active_tab_id = id;
                        browser_tabs.push(tab);
                        sync_tabs_snapshot(active_tab_id, &browser_tabs);
                    }
                }
                WindowCmd::BrowserSwitchTab(id) => {
                    if browser_tabs.iter().any(|t| t.id == id) {
                        active_tab_id = id;
                        show_active_tab(&browser_tabs, active_tab_id, is_browser_visible, look.rect);
                        sync_tabs_snapshot(active_tab_id, &browser_tabs);
                    }
                }
                WindowCmd::BrowserCloseTab(id) => {
                    if let Some(pos) = browser_tabs.iter().position(|t| t.id == id) {
                        let removed = browser_tabs.remove(pos);
                        let _ = removed.webview.set_visible(false);
                        drop(removed);
                        if browser_tabs.is_empty() {
                            // Son sekme kapanırsa boş adres başlangıç sayfasını açar
                            let new_id = next_tab_id;
                            next_tab_id += 1;
                            if let Some(tab) = build_child_tab(
                                &window,
                                &mut browser_web_context,
                                new_id,
                                "",
                                is_browser_visible,
                                look,
                            ) {
                                active_tab_id = new_id;
                                browser_tabs.push(tab);
                            } else {
                                active_tab_id = 0;
                            }
                        } else if active_tab_id == id {
                            let next_idx = pos.min(browser_tabs.len() - 1);
                            active_tab_id = browser_tabs[next_idx].id;
                            show_active_tab(&browser_tabs, active_tab_id, is_browser_visible, look.rect);
                        }
                        sync_tabs_snapshot(active_tab_id, &browser_tabs);
                    }
                }
                WindowCmd::BrowserNavigate(target_url) => {
                    if !is_webview_url_allowed(&target_url) {
                        return;
                    }
                    set_native_browser_url(&target_url);
                    if let Some(tab) = browser_tabs.iter_mut().find(|t| t.id == active_tab_id) {
                        tab.url = target_url.clone();
                        let _ = tab.webview.load_url(&target_url);
                        show_active_tab(&browser_tabs, active_tab_id, is_browser_visible, look.rect);
                        sync_tabs_snapshot(active_tab_id, &browser_tabs);
                    }
                }
                WindowCmd::BrowserHome => {
                    let home = default_home_url();
                    set_native_browser_url(&home);
                    if let Some(tab) = browser_tabs.iter_mut().find(|t| t.id == active_tab_id) {
                        tab.url = home.clone();
                        let _ = tab.webview.load_url(&home);
                        show_active_tab(&browser_tabs, active_tab_id, is_browser_visible, look.rect);
                        sync_tabs_snapshot(active_tab_id, &browser_tabs);
                    }
                }
                WindowCmd::BrowserBack => {
                    if let Some(tab) = browser_tabs.iter().find(|t| t.id == active_tab_id) {
                        let _ = tab.webview.evaluate_script("window.history.back()");
                    }
                }
                WindowCmd::BrowserForward => {
                    if let Some(tab) = browser_tabs.iter().find(|t| t.id == active_tab_id) {
                        let _ = tab.webview.evaluate_script("window.history.forward()");
                    }
                }
                WindowCmd::BrowserReload => {
                    if let Some(tab) = browser_tabs.iter().find(|t| t.id == active_tab_id) {
                        let _ = tab.webview.evaluate_script("window.location.reload()");
                    }
                }
                WindowCmd::BrowserEval {
                    tab_id,
                    expected_origin,
                    script,
                } => {
                    if let Some(tab) = browser_tabs.iter().find(|t| t.id == active_tab_id)
                        && can_eval_on_tab(
                            tab.id,
                            &tab.url,
                            tab_id,
                            expected_origin.as_deref(),
                        )
                    {
                        let _ = tab.webview.evaluate_script(&script);
                    }
                }
                WindowCmd::TabNavigated { id, url } => {
                    let trimmed = url.trim();
                    if !trimmed.is_empty() && !is_main_minus_ui_url(trimmed) {
                        if let Some(tab) = browser_tabs.iter_mut().find(|t| t.id == id) {
                            tab.url = trimmed.to_string();
                        }
                        if id == active_tab_id {
                            set_native_browser_url(trimmed);
                            show_active_tab(&browser_tabs, active_tab_id, is_browser_visible, look.rect);
                        }
                        sync_tabs_snapshot(active_tab_id, &browser_tabs);
                    }
                }
                WindowCmd::BrowserZoom(percent) => {
                    look.zoom = percent;
                    for tab in &browser_tabs {
                        let _ = tab.webview.zoom(f64::from(percent) / 100.0);
                    }
                }
                WindowCmd::SetTheme { light } => {
                    look.light = light;
                    window.set_theme(Some(if light { tao::window::Theme::Light } else { tao::window::Theme::Dark }));
                    let _ = webview.set_background_color(look.background());
                    for tab in &browser_tabs {
                        let _ = tab.webview.set_theme(look.theme());
                        let _ = tab.webview.set_background_color(look.background());
                    }
                }
                WindowCmd::FocusWindow => {
                    bring_window_to_front(&window, &webview);
                    apply_bounds(&window, &webview, window.inner_size());
                }
                WindowCmd::PcUse { sid } => match &mut pc_panel {
                    Some(panel) => panel.follow(&sid),
                    None => pc_panel = pc_use::PcPanel::open(target, &mut web_context, &app_origin, &sid, look.background()),
                },
                WindowCmd::PcPanel(ask) => match (ask, &mut pc_panel) {
                    (PanelAsk::Drag, Some(panel)) => panel.drag(),
                    (PanelAsk::Done, Some(panel)) => panel.finished(),
                    (PanelAsk::Close, _) => pc_panel = None,
                    (PanelAsk::Open, Some(panel)) => {
                        let open = serde_json::json!({ "detail": { "id": panel.sid() } });
                        let _ = webview.evaluate_script(&format!("window.dispatchEvent(new CustomEvent('minus:open-session', {open}))"));
                        bring_window_to_front(&window, &webview);
                    }
                    (_, None) => {}
                },
            },
            _ => {}
        }
        if let Some(panel) = &pc_panel {
            if panel.keep(main_hwnd) {
                // Öndeki pencerenin değiştiğini haber veren bir olay gelmez; panel açıkken arada bakılır.
                *control_flow = tao::event_loop::ControlFlow::WaitUntil(std::time::Instant::now() + std::time::Duration::from_millis(250));
            } else {
                pc_panel = None;
            }
        }
    });
}

#[cfg(test)]
mod webview_url_policy_tests {
    use super::is_webview_url_allowed;

    #[test]
    fn webview_url_policy_blocks_dangerous_schemes_and_exact_engine_ports_only() {
        assert!(!is_webview_url_allowed("http://127.0.0.1:18081/v1/chat"));
        assert!(!is_webview_url_allowed("http://localhost:47831/v1/models"));
        assert!(!is_webview_url_allowed("http://[::1]:18081/"));
        assert!(!is_webview_url_allowed("http://[::ffff:127.0.0.1]:47831/"));
        assert!(!is_webview_url_allowed("http://2130706433:18081/"));
        assert!(!is_webview_url_allowed("http://127.0.0.1:9222/json/list"));
        assert!(!is_webview_url_allowed("http://127.0.0.1:18500/v1/embeddings"));
        assert!(!is_webview_url_allowed("http://169.254.169.254/latest/meta-data"));
        assert!(!is_webview_url_allowed("JAVASCRIPT:alert(1)"));
        assert!(!is_webview_url_allowed("file:///C:/Windows/win.ini"));
        assert!(!is_webview_url_allowed("http://127.0.0.1:180810/"));
        assert!(is_webview_url_allowed("about:blank"));
        assert!(is_webview_url_allowed("http://127.0.0.1:18089/"));
        assert!(is_webview_url_allowed(concat!("ht", "tp://127.0.0.1:8765/browser-home?port=18081")));
        assert!(!is_webview_url_allowed(concat!("ht", "tp://127.0.0.1:8765/api/status")));
        assert!(is_webview_url_allowed("https://docs.rs/axum"));
    }

    #[test]
    fn same_app_origin_requires_exact_host_and_port_boundary() {
        use super::is_same_app_origin;
        let origin = "http://127.0.0.1:8765";
        assert!(is_same_app_origin(origin, origin));
        assert!(is_same_app_origin(&format!("{origin}/"), origin));
        assert!(is_same_app_origin(&format!("{origin}/api/status"), origin));
        assert!(is_same_app_origin(&format!("{origin}?tab=1"), origin));
        assert!(is_same_app_origin(&format!("{origin}#top"), origin));
        assert!(!is_same_app_origin(&format!("{origin}.spoof/"), origin));
        assert!(!is_same_app_origin(&format!("{origin}0/"), origin));
        assert!(!is_same_app_origin(&format!("{origin}@spoof/"), origin));
        assert!(!is_same_app_origin("data:text/html,<h1>blocked</h1>", origin));
    }

    #[test]
    fn cdp_port_is_disabled_by_default_and_browser_eval_checks_tab_and_origin() {
        use super::{build_webview2_flags, can_eval_on_tab};
        let off = build_webview2_flags(false);
        assert!(!off.contains("--remote-debugging-port"), "CDP kapalıyken port bayrağı olmamalı: {off}");
        let on = build_webview2_flags(true);
        assert!(on.contains("--remote-debugging-port=9222"));
        assert!(on.contains("--remote-debugging-address=127.0.0.1"));

        // BrowserEval fail-closed TOCTOU + ana UI + tehlikeli şema/port koruması
        assert!(can_eval_on_tab(2, "https://example.com/page", Some(2), Some("https://example.com")));
        assert!(!can_eval_on_tab(2, "https://example.com/page", None, Some("https://example.com")));
        assert!(!can_eval_on_tab(2, "https://example.com/page", Some(2), None));
        assert!(!can_eval_on_tab(3, "https://example.com/page", Some(2), Some("https://example.com")));
        assert!(!can_eval_on_tab(2, "https://evil.example/page", Some(2), Some("https://example.com")));
        assert!(!can_eval_on_tab(2, "http://127.0.0.1:8765/", Some(2), Some("http://127.0.0.1:8765")));
        assert!(!can_eval_on_tab(2, "http://127.0.0.1:18081/", Some(2), Some("http://127.0.0.1:18081")));
        assert!(!can_eval_on_tab(2, "file:///C:/Windows/win.ini", Some(2), Some("file://")));
        assert!(!can_eval_on_tab(2, "javascript:alert(1)", Some(2), Some("https://example.com")));
    }

    #[test]
    fn extract_app_origin_splits_query_and_fragment_and_restricts_about_blob() {
        use super::{extract_app_origin, is_main_webview_nav_allowed};
        assert_eq!(
            extract_app_origin("http://127.0.0.1:8765?tab=1#top"),
            "http://127.0.0.1:8765"
        );
        assert_eq!(
            extract_app_origin("http://127.0.0.1:8765#frag"),
            "http://127.0.0.1:8765"
        );
        let origin = "http://127.0.0.1:8765";
        assert!(is_main_webview_nav_allowed("about:blank", origin));
        assert!(!is_main_webview_nav_allowed("about:srcdoc", origin));
        assert!(!is_main_webview_nav_allowed("about:config", origin));
        assert!(is_main_webview_nav_allowed("blob:http://127.0.0.1:8765/uuid-1", origin));
        assert!(!is_main_webview_nav_allowed("blob:https://evil.example/uuid-1", origin));
        assert!(!is_main_webview_nav_allowed("blob:null/uuid-1", origin));
    }
}

//! Gömülü tarayıcı sekmelerine ve görünüme gelen komutlar.

use super::*;
use wry::WebViewExtWindows;

const PANE_IDLE: std::time::Duration = std::time::Duration::from_secs(600);

/// Gömülü tarayıcının sekmeleri ve görünümü.
pub(super) struct BrowserPane {
    context: wry::WebContext,
    tabs: Vec<NativeTab>,
    active: u32,
    next_id: u32,
    visible: bool,
    hidden_since: std::time::Instant,
    pub(super) look: Look,
}

impl BrowserPane {
    pub(super) fn new() -> Self {
        Self {
            context: wry::WebContext::new(Some(store_dir().join("webview2-browser-profile"))),
            tabs: Vec::new(),
            active: 0,
            next_id: 1,
            visible: false,
            hidden_since: std::time::Instant::now(),
            look: Look {
                rect: wry::Rect {
                    position: wry::dpi::Position::Physical(wry::dpi::PhysicalPosition::new(640, 84)),
                    size: wry::dpi::Size::Physical(wry::dpi::PhysicalSize::new(580, 680)),
                },
                light: false,
                zoom: 100,
            },
        }
    }

    pub(super) fn handle(&mut self, window: &tao::window::Window, webview: &wry::WebView, cmd: WindowCmd) {
        match cmd {
            WindowCmd::SetBrowserLayout {
                visible,
                x,
                y,
                width,
                height,
            } => self.set_layout(window, visible, (x, y), (width, height)),
            // Kayıtlı sekmeler panel açılınca yüklenir. Ondan önce gelen sayfa onların yanına eklenir; yoksa ya onların
            // üstüne yazılır ya da hiç açılmazdı.
            WindowCmd::BrowserNewTab(url) | WindowCmd::BrowserNavigate(url) if self.tabs.is_empty() => {
                let url = if url.trim().is_empty() { default_home_url() } else { url };
                if is_webview_url_allowed(&url) {
                    self.active =
                        open_first_tabs(window, &mut self.context, &mut self.tabs, &mut self.next_id, self.visible, self.look, Some(&url));
                }
            }
            WindowCmd::BrowserNewTab(target_url) => self.new_tab(window, &target_url),
            WindowCmd::BrowserSwitchTab(id) => {
                if self.tabs.iter().any(|t| t.id == id) {
                    self.active = id;
                    self.show_active(window);
                    sync_tabs_snapshot(self.active, &self.tabs);
                }
            }
            WindowCmd::BrowserCloseTab(id) => self.close_tab(window, id),
            WindowCmd::BrowserNavigate(target_url) => {
                if is_webview_url_allowed(&target_url) {
                    self.load_in_active(window, &target_url);
                }
            }
            WindowCmd::BrowserHome => self.load_in_active(window, &default_home_url()),
            WindowCmd::BrowserBack => self.run_in_active("window.history.back()"),
            WindowCmd::BrowserForward => self.run_in_active("window.history.forward()"),
            WindowCmd::BrowserReload => self.run_in_active("window.location.reload()"),
            WindowCmd::BrowserEval {
                tab_id,
                expected_origin,
                script,
            } => {
                if let Some(tab) = self.tabs.iter().find(|t| t.id == self.active)
                    && can_eval_on_tab(
                        tab.id,
                        &tab.url,
                        tab_id,
                        expected_origin.as_deref(),
                    )
                    && let Some(view) = &tab.webview
                {
                    let _ = view.evaluate_script(&script);
                }
            }
            WindowCmd::TabNavigated { id, url } => self.tab_navigated(id, &url),
            WindowCmd::BrowserZoom(percent) => {
                self.look.zoom = percent;
                for view in self.tabs.iter().filter_map(|t| t.webview.as_ref()) {
                    let _ = view.zoom(f64::from(percent) / 100.0);
                }
            }
            WindowCmd::SetTheme { light } => self.set_theme(window, webview, light),
            WindowCmd::TrimBrowser => self.trim(),
            // Pencere ve canlı panel komutları olay döngüsünde işlenir.
            WindowCmd::FocusWindow | WindowCmd::PcUse { .. } | WindowCmd::PcPanel(_) | WindowCmd::ViewLost => {}
        }
    }

    /// Panelin yeri ve görünürlüğü; ilk açılışta kayıtlı sekmeler yüklenir.
    fn set_layout(&mut self, window: &tao::window::Window, visible: bool, (x, y): (i32, i32), (width, height): (u32, u32)) {
            if self.visible && !visible {
                self.hidden_since = std::time::Instant::now();
            }
            self.visible = visible;
            if visible && width > 20 && height > 20 {
                self.look.rect = wry::Rect {
                    position: wry::dpi::Position::Physical(
                        wry::dpi::PhysicalPosition::new(x, y),
                    ),
                    size: wry::dpi::Size::Physical(wry::dpi::PhysicalSize::new(
                        width, height,
                    )),
                };
            }
            if visible && self.tabs.is_empty() && width > 20 && height > 20 {
                self.active = open_first_tabs(window, &mut self.context, &mut self.tabs, &mut self.next_id, true, self.look, None);
            } else {
                self.show_active(window);
            }
    }

    /// Yeni sekme açar; sınır dolunca etkin olmayan en eskisi kapanır.
    fn new_tab(&mut self, window: &tao::window::Window, target_url: &str) {
            let id = self.next_id;
            self.next_id += 1;
            if let Some(tab) = build_child_tab(
                window,
                &mut self.context,
                id,
                target_url,
                self.visible,
                self.look,
            ) {
                while self.tabs.len() >= MAX_NATIVE_TABS {
                    let evict_idx = self.tabs
                        .iter()
                        .position(|t| t.id != self.active)
                        .unwrap_or(0);
                    drop(self.tabs.remove(evict_idx));
                }
                for view in self.tabs.iter().filter_map(|t| t.webview.as_ref()) {
                    let _ = view.set_visible(false);
                }
                self.active = id;
                self.tabs.push(tab);
                sync_tabs_snapshot(self.active, &self.tabs);
            }
    }

    /// Sekmeyi kapatır; son sekme kapanırsa başlangıç sayfası açılır.
    fn close_tab(&mut self, window: &tao::window::Window, id: u32) {
            if let Some(pos) = self.tabs.iter().position(|t| t.id == id) {
                drop(self.tabs.remove(pos));
                if self.tabs.is_empty() {
                    // Son sekme kapanırsa boş adres başlangıç sayfasını açar
                    let new_id = self.next_id;
                    self.next_id += 1;
                    if let Some(tab) = build_child_tab(
                        window,
                        &mut self.context,
                        new_id,
                        "",
                        self.visible,
                        self.look,
                    ) {
                        self.active = new_id;
                        self.tabs.push(tab);
                    } else {
                        self.active = 0;
                    }
                } else if self.active == id {
                    let next_idx = pos.min(self.tabs.len() - 1);
                    self.active = self.tabs[next_idx].id;
                    self.show_active(window);
                }
                sync_tabs_snapshot(self.active, &self.tabs);
            }
    }

    /// Sayfa kendi içinde gezindiğinde sekme adresini günceller.
    fn tab_navigated(&mut self, id: u32, url: &str) {
            let trimmed = url.trim();
            if !trimmed.is_empty() && !is_main_minus_ui_url(trimmed) {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) {
                    tab.url = trimmed.to_string();
                }
                if id == self.active {
                    set_native_browser_url(trimmed);
                    show_active_tab(&self.tabs, self.active, self.visible, self.look.rect);
                }
                sync_tabs_snapshot(self.active, &self.tabs);
            }
    }

    /// Pencere ve sekmelerin açık ya da koyu teması.
    fn set_theme(&mut self, window: &tao::window::Window, webview: &wry::WebView, light: bool) {
            self.look.light = light;
            window.set_theme(Some(if light { tao::window::Theme::Light } else { tao::window::Theme::Dark }));
            let _ = webview.set_background_color(self.look.background());
            for view in self.tabs.iter().filter_map(|t| t.webview.as_ref()) {
                let _ = view.set_theme(self.look.theme());
                let _ = view.set_background_color(self.look.background());
            }
    }

    /// Etkin sekmede adresi açar.
    fn load_in_active(&mut self, window: &tao::window::Window, url: &str) {
        set_native_browser_url(url);
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == self.active) {
            tab.url = url.to_string();
            if let Some(view) = &tab.webview {
                let _ = view.load_url(url);
            }
            self.show_active(window);
            sync_tabs_snapshot(self.active, &self.tabs);
        }
    }

    /// Etkin sekmeyi, panel açıksa sayfasını da kurarak gösterir.
    fn show_active(&mut self, window: &tao::window::Window) {
        if self.visible {
            wake_tab(window, &mut self.context, &mut self.tabs, self.active, true, self.look);
        }
        show_active_tab(&self.tabs, self.active, self.visible, self.look.rect);
    }

    /// Panel uzun süredir kapalıysa sayfalar bellekten atılır; adresler kalır ve panel açılınca etkin sayfa yeniden yüklenir.
    fn trim(&mut self) {
        // Müzik çalan, dosya indiren ya da içine yazı yazılmış bir sayfa varsa hiçbiri atılmaz.
        let busy = |t: &NativeTab| t.typed.get() || t.downloads.get() > 0 || t.webview.as_ref().is_some_and(is_playing_audio);
        if self.visible || self.hidden_since.elapsed() < PANE_IDLE || self.tabs.iter().any(busy) {
            return;
        }
        for tab in &mut self.tabs {
            tab.webview = None;
        }
        sync_tabs_snapshot(self.active, &self.tabs);
    }

    fn run_in_active(&self, script: &str) {
        if let Some(view) = self.tabs.iter().find(|t| t.id == self.active).and_then(|t| t.webview.as_ref()) {
            let _ = view.evaluate_script(script);
        }
    }
}

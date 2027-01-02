//! Model bilgisayarı kullanırken ekranda görünenler: her pencerenin üstünde duran canlı panel ve tıklanan yerde açılan halka.
//! İkisi de ekran görüntüsüne girmez, pencere listesinde görünmez ve odağı almaz; modelin işini etkilemez.
use super::{is_devtools_enabled, is_main_webview_nav_allowed, send_window_cmd, WindowCmd};
use std::sync::{
    atomic::{AtomicIsize, Ordering},
    mpsc::{channel, Sender},
    OnceLock,
};
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetMonitorInfoW, MonitorFromWindow, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER,
    BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, DIB_RGB_COLORS, HGDIOBJ, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Panelin sayfadan gelen istekleri.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelAsk {
    /// Minus'un penceresini o sohbetle öne getirir.
    Open,
    /// Yanıt bitti; kişi zaten Minus'a bakıyorsa panel kapanır.
    Done,
    Close,
    Drag,
}

impl PanelAsk {
    fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "pc:open" => Self::Open,
            "pc:done" => Self::Done,
            "pc:close" => Self::Close,
            "pc:drag" => Self::Drag,
            _ => return None,
        })
    }
}

const PANEL_SIZE: (f64, f64) = (384.0, 208.0);
const PANEL_GAP: i32 = 16;

static PANEL: AtomicIsize = AtomicIsize::new(0);
static MARK: AtomicIsize = AtomicIsize::new(0);

fn panel_hwnd() -> Option<HWND> {
    let raw = PANEL.load(Ordering::Acquire);
    (raw != 0).then_some(HWND(raw as *mut _))
}

/// Panel ya da tıklama halkası mı? Model bunları pencere saymaz.
pub fn is_overlay(hwnd: HWND) -> bool {
    let raw = hwnd.0 as isize;
    raw != 0 && (raw == PANEL.load(Ordering::Acquire) || raw == MARK.load(Ordering::Acquire))
}

/// Model bu sohbette bilgisayarı kullanıyor: canlı panel o sohbeti izler.
pub fn show_pc_use(sid: &str) {
    if !sid.is_empty() {
        send_window_cmd(WindowCmd::PcUse { sid: sid.to_string() });
    }
}

pub(super) struct PcPanel {
    window: tao::window::Window,
    webview: wry::WebView,
    sid: String,
    done: bool,
}

impl PcPanel {
    pub(super) fn open(
        target: &tao::event_loop::EventLoopWindowTarget<WindowCmd>,
        web_context: &mut wry::WebContext,
        origin: &str,
        sid: &str,
        background: wry::RGBA,
    ) -> Option<Self> {
        use tao::platform::windows::{WindowBuilderExtWindows, WindowExtWindows};
        use wry::WebViewBuilderExtWindows;
        let window = tao::window::WindowBuilder::new()
            .with_title("Minus bilgisayarı kullanıyor")
            .with_inner_size(tao::dpi::LogicalSize::new(PANEL_SIZE.0, PANEL_SIZE.1))
            .with_decorations(false)
            .with_undecorated_shadow(true)
            .with_resizable(false)
            .with_always_on_top(true)
            .with_skip_taskbar(true)
            .with_content_protection(true)
            .with_focusable(false)
            .with_focused(false)
            .with_visible(false)
            .build(target)
            .map_err(|e| eprintln!("[minus] canlı panel açılamadı: {e}"))
            .ok()?;
        let hwnd = HWND(window.hwnd() as *mut _);
        let nav_origin = origin.to_string();
        let webview = wry::WebViewBuilder::new_with_web_context(web_context)
            .with_url(format!("{origin}/pc.html?sid={sid}"))
            .with_background_color(background)
            .with_devtools(is_devtools_enabled())
            .with_focused(false)
            .with_browser_accelerator_keys(false)
            .with_navigation_handler(move |url| is_main_webview_nav_allowed(&url, &nav_origin))
            .with_ipc_handler(|req| {
                if let Some(ask) = PanelAsk::parse(req.body()) {
                    send_window_cmd(WindowCmd::PcPanel(ask));
                }
            })
            .build(&window)
            .map_err(|e| eprintln!("[minus] canlı panel çizilemedi: {e}"))
            .ok()?;
        // SAFETY: pencere bu iş parçacığında yeni açıldı.
        unsafe {
            let round = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, (&raw const round).cast(), size_of_val(&round) as u32);
        }
        let front = unsafe { GetForegroundWindow() };
        if let (Some(work), Some(area)) = (work_area(front), window_rect(hwnd)) {
            let (x, y) = corner(work, area, true);
            place(hwnd, x, y);
        }
        PANEL.store(hwnd.0 as isize, Ordering::Release);
        Some(Self { window, webview, sid: sid.to_string(), done: false })
    }

    pub(super) fn is(&self, id: tao::window::WindowId) -> bool {
        self.window.id() == id
    }

    pub(super) fn sid(&self) -> &str {
        &self.sid
    }

    /// Yeni bir iş başladı: aynı panel o sohbeti izler.
    pub(super) fn follow(&mut self, sid: &str) {
        if self.done || self.sid != sid {
            self.sid = sid.to_string();
            self.done = false;
            let _ = self.webview.evaluate_script(&format!("window.minusPc?.({})", serde_json::json!(sid)));
        }
    }

    pub(super) fn finished(&mut self) {
        self.done = true;
    }

    pub(super) fn drag(&self) {
        let _ = self.window.drag_window();
    }

    /// Kişi Minus'a bakarken sohbet zaten görünür, panel gizlenir. İş de bittiyse `false` döner: panel kapanmalı.
    pub(super) fn keep(&self, main: HWND) -> bool {
        // SAFETY: yalnızca pencere durumu sorulur ve panel gösterilip gizlenir.
        unsafe {
            let looking = GetForegroundWindow() == main && !IsIconic(main).as_bool();
            let Some(hwnd) = panel_hwnd() else { return false };
            if looking == IsWindowVisible(hwnd).as_bool() {
                let show = if looking { SWP_HIDEWINDOW } else { SWP_SHOWWINDOW };
                let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | show);
            }
            !(looking && self.done)
        }
    }
}

impl Drop for PcPanel {
    fn drop(&mut self) {
        PANEL.store(0, Ordering::Release);
    }
}

fn window_rect(hwnd: HWND) -> Option<RECT> {
    let mut r = RECT::default();
    // SAFETY: yerel değişkene yazar.
    unsafe { GetWindowRect(hwnd, &mut r) }.ok().map(|()| r)
}

/// Pencerenin bulunduğu ekranın görev çubuğu dışında kalan yeri.
fn work_area(hwnd: HWND) -> Option<RECT> {
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: yerel değişkene yazar; geçersiz pencere için en yakın ekran döner.
    unsafe { GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info) }.as_bool().then_some(info.rcWork)
}

/// Çalışma alanının sağ ya da sol alt köşesi.
fn corner(work: RECT, panel: RECT, right: bool) -> (i32, i32) {
    let (w, h) = (panel.right - panel.left, panel.bottom - panel.top);
    (if right { work.right - w - PANEL_GAP } else { work.left + PANEL_GAP }, work.bottom - h - PANEL_GAP)
}

fn place(hwnd: HWND, x: i32, y: i32) {
    // SAFETY: eşzamansızdır, başka iş parçacığının penceresini beklemez.
    let _ = unsafe { SetWindowPos(hwnd, None, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS) };
}

fn near(r: RECT, (x, y): (i32, i32)) -> bool {
    x >= r.left - PANEL_GAP && x < r.right + PANEL_GAP && y >= r.top - PANEL_GAP && y < r.bottom + PANEL_GAP
}

/// Model panelin durduğu yere dokunacaksa panel karşı köşeye geçer; tık altındaki programa gider.
pub fn step_aside(point: (i32, i32)) {
    let Some(hwnd) = panel_hwnd() else { return };
    // SAFETY: yalnızca görünürlük sorulur.
    if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
        return;
    }
    let (Some(now), Some(work)) = (window_rect(hwnd), work_area(hwnd)) else { return };
    if !near(now, point) {
        return;
    }
    let on_right = now.left.midpoint(now.right) > work.left.midpoint(work.right);
    let (x, y) = corner(work, now, !on_right);
    place(hwnd, x, y);
    let asked = Instant::now();
    while asked.elapsed() < Duration::from_millis(400) && window_rect(hwnd).is_some_and(|r| near(r, point)) {
        std::thread::sleep(Duration::from_millis(5));
    }
}

// ---- Tıklama halkası ----

const RING_TIME: Duration = Duration::from_millis(520);

/// Modelin dokunduğu noktada kısa bir halka gösterir; çağıranı bekletmez.
pub fn mark_click(point: (i32, i32)) {
    static RINGS: OnceLock<Sender<(i32, i32)>> = OnceLock::new();
    let rings = RINGS.get_or_init(|| {
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            // SAFETY: yalnızca bu iş parçacığının ölçek ayarıdır.
            unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
            while let Ok(first) = rx.recv() {
                let mut next = Some(first);
                while let Some(point) = next.take() {
                    next = show_ring(point, || rx.try_recv().ok());
                }
            }
        });
        tx
    });
    let _ = rings.send(point);
}

/// Halkayı büyüyüp solarak çizer. Bu sırada yeni bir tık gelirse yarıda keser ve onu döner.
fn show_ring(point: (i32, i32), newer: impl Fn() -> Option<(i32, i32)>) -> Option<(i32, i32)> {
    // SAFETY: pencere, bellek DC'si ve bitmap bu işlevde açılır, bu işlevde kapanır; `bits` bitmap yaşadıkça geçerlidir.
    unsafe {
        let style = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let hwnd = CreateWindowExW(style, w!("Static"), None, WS_POPUP, point.0, point.1, 1, 1, None, None, None, None).ok()?;
        let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
        MARK.store(hwnd.0 as isize, Ordering::Release);
        let side = (96 * GetDpiForWindow(hwnd).max(96) / 96) as i32;
        let dc = CreateCompatibleDC(None);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: side, biHeight: -side, biPlanes: 1, biBitCount: 32, ..Default::default() },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let mut next = None;
        if let Ok(bitmap) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
            let old = SelectObject(dc, HGDIOBJ(bitmap.0));
            let pixels = std::slice::from_raw_parts_mut(bits.cast::<[u8; 4]>(), (side * side) as usize);
            let (at, size, from) = (POINT { x: point.0 - side / 2, y: point.1 - side / 2 }, SIZE { cx: side, cy: side }, POINT::default());
            let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
            let began = Instant::now();
            while next.is_none() && began.elapsed() < RING_TIME {
                draw_ring(pixels, side, began.elapsed().as_secs_f32() / RING_TIME.as_secs_f32());
                let _ = UpdateLayeredWindow(hwnd, None, Some(&at), Some(&size), Some(dc), Some(&from), COLORREF(0), Some(&blend), ULW_ALPHA);
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&msg);
                }
                std::thread::sleep(Duration::from_millis(15));
                next = newer();
            }
            SelectObject(dc, old);
            let _ = DeleteObject(HGDIOBJ(bitmap.0));
        }
        let _ = DeleteDC(dc);
        MARK.store(0, Ordering::Release);
        let _ = DestroyWindow(hwnd);
        next
    }
}

/// `t` 0'dan 1'e giderken halka büyür ve solar. Koyu dış çizgi açık zeminde de görünmesini sağlar.
fn draw_ring(pixels: &mut [[u8; 4]], side: i32, t: f32) {
    let (half, unit) = (side as f32 / 2.0, side as f32 / 96.0);
    let radius = (14.0 + 26.0 * (1.0 - (1.0 - t) * (1.0 - t))) * unit;
    let fade = (1.0 - t).min(0.5) * 2.0;
    let edge = |distance: f32, width: f32| (width - distance + 0.5).clamp(0.0, 1.0);
    for (i, px) in pixels.iter_mut().enumerate() {
        let (x, y) = ((i as i32 % side) as f32 + 0.5 - half, (i as i32 / side) as f32 + 0.5 - half);
        let d = x.hypot(y);
        let mint = edge((d - radius).abs(), 2.0 * unit).max(edge(d, 4.0 * unit));
        let dark = edge((d - radius).abs(), 3.5 * unit).max(edge(d, 5.5 * unit)) * 0.55;
        let alpha = mint + dark * (1.0 - mint);
        // Renk, saydamlıkla çarpılmış BGRA'dır; koyu kısım siyahtır.
        *px = [158.0 * mint * fade, 223.0 * mint * fade, 0.0, 255.0 * alpha * fade].map(|v| v as u8);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORK: RECT = RECT { left: 0, top: 0, right: 1920, bottom: 1140 };

    #[test]
    fn the_panel_moves_out_from_under_a_click() {
        let size = RECT { left: 0, top: 0, right: 480, bottom: 260 };
        let (x, y) = corner(WORK, size, true);
        let right = RECT { left: x, top: y, right: x + 480, bottom: y + 260 };
        let (x, y) = corner(WORK, size, false);
        let left = RECT { left: x, top: y, right: x + 480, bottom: y + 260 };
        assert!(right.right < WORK.right && right.bottom < WORK.bottom && left.left > WORK.left);
        for point in [(1500, 900), (right.left, right.top), (1900, 1120)] {
            assert!(near(right, point) && !near(left, point), "{point:?}");
        }
        assert!(!near(right, (900, 500)));
    }

    #[test]
    fn the_ring_is_premultiplied_and_fades_out() {
        let side = 96;
        let mut px = vec![[0u8; 4]; (side * side) as usize];
        let strongest = |px: &[[u8; 4]]| px.iter().map(|p| p[3]).max().unwrap();
        draw_ring(&mut px, side, 0.0);
        assert!(strongest(&px) > 240 && px.iter().all(|p| p[..3].iter().all(|c| *c <= p[3])));
        assert_eq!(px[0], [0; 4], "köşeler saydam");
        draw_ring(&mut px, side, 1.0);
        assert_eq!(strongest(&px), 0);
    }

    #[test]
    fn only_known_requests_come_from_the_page() {
        assert_eq!(PanelAsk::parse("pc:open"), Some(PanelAsk::Open));
        assert_eq!(PanelAsk::parse("theme:dark"), None);
    }
}

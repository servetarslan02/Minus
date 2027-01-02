//! Görünümlerin bellek ayarları ve çöken görünümün yeniden kurulması.

use super::*;
use webview2_com::{DownloadStartingEventHandler, Microsoft::Web::WebView2::Win32::*, ProcessFailedEventHandler, StateChangedEventHandler};
use windows_core::Interface;
use wry::{WebViewBuilderExtWindows, WebViewExtWindows};

/// Ekran kartı ayrı süreç yerine tarayıcı sürecinde çalışır: aynı donanım çizimi, ölçümde 40–65 MB daha az bellek.
/// wry'nin kendi varsayılanları bu ayar verilince düştüğü için yeniden yazılır.
const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --in-process-gpu";

/// Aynı veri klasörünü paylaşan görünümler farklı ayar kabul etmez; Minus'un bütün görünümleri buradan kurulur.
pub(super) fn view_builder(context: &mut wry::WebContext) -> wry::WebViewBuilder<'_> {
    wry::WebViewBuilder::new_with_web_context(context).with_additional_browser_args(BROWSER_ARGS)
}

/// Küçültülmüş pencerede WebView2 önbelleklerini bırakır; sayfa çalışmaya devam eder, geri açılınca eski hâline döner.
pub(super) fn set_low_memory(webview: &wry::WebView, low: bool) {
    let level = if low { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW } else { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL };
    // SAFETY: görünüm bu iş parçacığında kuruldu ve yaşıyor.
    let done = unsafe {
        webview.controller().CoreWebView2().and_then(|view| view.cast::<ICoreWebView2_19>()).and_then(|view| view.SetMemoryUsageTargetLevel(level))
    };
    if let Err(e) = done {
        eprintln!("[minus] bellek düzeyi ayarlanamadı: {e}");
    }
}

/// Tarayıcı süreci ölürse (ekran kartı sürücüsü de buna dahil) pencere boş kalmasın.
pub(super) fn watch_view_crash(webview: &wry::WebView) {
    let handler = ProcessFailedEventHandler::create(Box::new(|_, args| {
        let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
        if let Some(args) = args {
            // SAFETY: WebView2'nin verdiği olay bilgisi okunur.
            unsafe { args.ProcessFailedKind(&raw mut kind)? };
        }
        if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED {
            send_window_cmd(WindowCmd::ViewLost);
        }
        Ok(())
    }));
    let mut token = 0_i64;
    // SAFETY: görünüm yaşıyor; dinleyici onunla birlikte kapanır.
    let done = unsafe { webview.controller().CoreWebView2().and_then(|view| view.add_ProcessFailed(&handler, &raw mut token)) };
    if let Err(e) = done {
        eprintln!("[minus] görünüm izlenemiyor: {e}");
    }
}

/// Ölen ana görünümün yerine yenisini kurar.
pub(super) fn rebuild_main_view(window: &tao::window::Window, context: &mut wry::WebContext, url: &str, app_origin: &str) -> Option<wry::WebView> {
    let loaded = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let view = build_main_view(window, context, url, app_origin, loaded).map_err(|e| eprintln!("[minus] görünüm yeniden kurulamadı: {e}")).ok()?;
    watch_view_crash(&view);
    fill_window(&view, window.inner_size());
    Some(view)
}

/// Sayfada süren indirme sayısını tutar. İndirme penceresi ve kayıt yeri WebView2'nin kendisinde kalır.
pub(super) fn watch_downloads(webview: &wry::WebView, tab: u32) -> std::rc::Rc<std::cell::Cell<u32>> {
    let running = std::rc::Rc::new(std::cell::Cell::new(0_u32));
    let count = running.clone();
    let started = DownloadStartingEventHandler::create(Box::new(move |view, args| {
        let Some(args) = args else { return Ok(()) };
        // SAFETY: WebView2'nin verdiği indirme bilgisi okunur.
        let download = unsafe { args.DownloadOperation()? };
        count.set(count.get() + 1);
        // İndirme adresi sekmenin sayfası değildir; öyle kaydedilirse panel her açılışta dosyayı yeniden indirir.
        if let Some(view) = view {
            let mut page = windows_core::PWSTR::null();
            // SAFETY: Görünümün o anki sayfa adresi okunur.
            unsafe { view.Source(&raw mut page)? };
            send_window_cmd(WindowCmd::TabNavigated { id: tab, url: webview2_com::take_pwstr(page) });
        }
        let count = count.clone();
        let changed = StateChangedEventHandler::create(Box::new(move |download, _| {
            let mut state = COREWEBVIEW2_DOWNLOAD_STATE::default();
            if let Some(download) = download {
                // SAFETY: Aynı indirmenin durumu okunur.
                unsafe { download.State(&raw mut state)? };
            }
            if state != COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS {
                count.set(count.get().saturating_sub(1));
            }
            Ok(())
        }));
        let mut token = 0_i64;
        // SAFETY: indirme yaşıyor; dinleyici onunla birlikte kapanır.
        unsafe { download.add_StateChanged(&changed, &raw mut token) }
    }));
    let mut token = 0_i64;
    // SAFETY: görünüm yaşıyor; dinleyici onunla birlikte kapanır.
    let done = unsafe {
        webview.controller().CoreWebView2().and_then(|view| view.cast::<ICoreWebView2_4>()).and_then(|view| view.add_DownloadStarting(&started, &raw mut token))
    };
    if let Err(e) = done {
        eprintln!("[minus] indirmeler izlenemiyor: {e}");
    }
    running
}

/// Sayfa şu an ses çalıyor mu.
pub(super) fn is_playing_audio(webview: &wry::WebView) -> bool {
    let mut playing = windows_core::BOOL::default();
    // SAFETY: görünüm yaşıyor; yalnız bir durum okunur.
    let read = unsafe {
        webview.controller().CoreWebView2().and_then(|view| view.cast::<ICoreWebView2_8>()).and_then(|view| view.IsDocumentPlayingAudio(&raw mut playing))
    };
    read.is_ok() && playing.as_bool()
}

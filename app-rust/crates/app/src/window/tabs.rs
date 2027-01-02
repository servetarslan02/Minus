use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Mutex, OnceLock,
};

pub const DEFAULT_HOME_URL: &str = "http://127.0.0.1:8765/browser-home";

pub fn default_home_url() -> String {
    let port = crate::server::actual_web_port().unwrap_or(8765);
    format!("{}/browser-home", minus_core::local_url(port))
}
/// Yerleşik otomatik çerez/GDPR/KVKK engelleyici + kozmetik reklam gizleyici + pasif konsol/ağ izleyici.
pub(super) const COOKIE_CONSENT_AUTO_DISMISS_JS: &str = r#"
(() => {
  if (window.__minusCookieShield) return;
  window.__minusCookieShield = true;

  // Pasif konsol & ağ hata tamponu + SPA/DOM sessizlik izleyicisi (0 ek süreç)
  window.__minusConsoleLog = window.__minusConsoleLog || [];
  window.__minusNetLog = window.__minusNetLog || [];
  window.__minusPendingNet = window.__minusPendingNet || 0;
  window.__minusLastMutTs = Date.now();
  if (!window.__minusMutObs && typeof MutationObserver === 'function') {
    try {
      window.__minusMutObs = new MutationObserver(() => { window.__minusLastMutTs = Date.now(); });
      window.__minusMutObs.observe(document.documentElement || document, { childList: true, subtree: true, attributes: false });
    } catch {}
  }
  window.__minusWaitIdle = (quietMs = 240, maxMs = 2000) => new Promise((resolve) => {
    const start = Date.now();
    const tick = () => {
      const elapsed = Date.now() - start;
      const quiet = Date.now() - (window.__minusLastMutTs || start);
      if (elapsed >= maxMs || ((window.__minusPendingNet || 0) <= 0 && quiet >= quietMs)) {
        resolve({ elapsed, pending: window.__minusPendingNet || 0 });
        return;
      }
      setTimeout(tick, 50);
    };
    setTimeout(tick, 40);
  });
  const pushLog = (arr, item) => {
    arr.push(item);
    if (arr.length > 40) arr.shift();
  };
  const safeStr = (x) => {
    try { return String(x); } catch { return '[Unstringifiable]'; }
  };
  const origErr = console.error.bind(console);
  const origWarn = console.warn.bind(console);
  console.error = (...a) => {
    pushLog(window.__minusConsoleLog, { level: 'error', ts: Date.now(), text: a.map(safeStr).join(' ').slice(0, 300) });
    return origErr(...a);
  };
  console.warn = (...a) => {
    pushLog(window.__minusConsoleLog, { level: 'warn', ts: Date.now(), text: a.map(safeStr).join(' ').slice(0, 300) });
    return origWarn(...a);
  };
  window.addEventListener('error', (e) => {
    pushLog(window.__minusConsoleLog, { level: 'uncaught', ts: Date.now(), text: String(e.message || e.error || '').slice(0, 300) });
  });
  window.addEventListener('unhandledrejection', (e) => {
    pushLog(window.__minusConsoleLog, { level: 'rejection', ts: Date.now(), text: String(e.reason?.message || e.reason || '').slice(0, 300) });
  });
  const safeLogUrl = (u) => String(u || '').split('?')[0].split('#')[0].slice(0, 220);
  if (typeof window.fetch === 'function') {
    const origFetch = window.fetch.bind(window);
    window.fetch = async (...args) => {
      const url = typeof args[0] === 'string' ? args[0] : (args[0]?.url || '');
      window.__minusPendingNet = (window.__minusPendingNet || 0) + 1;
      try {
        const res = await origFetch(...args);
        if (res.status >= 400) pushLog(window.__minusNetLog, { kind: 'fetch', status: res.status, url: safeLogUrl(url), ts: Date.now() });
        return res;
      } catch (err) {
        pushLog(window.__minusNetLog, { kind: 'fetch_err', status: 0, url: safeLogUrl(url), error: String(err?.message || err).slice(0, 140), ts: Date.now() });
        throw err;
      } finally {
        window.__minusPendingNet = Math.max(0, (window.__minusPendingNet || 1) - 1);
      }
    };
  }
  if (typeof XMLHttpRequest === 'function' && !XMLHttpRequest.prototype.__minusWrapped) {
    XMLHttpRequest.prototype.__minusWrapped = true;
    const origOpen = XMLHttpRequest.prototype.open;
    const origSend = XMLHttpRequest.prototype.send;
    XMLHttpRequest.prototype.open = function(m, u, ...rest) {
      this.__minusUrl = safeLogUrl(u);
      return origOpen.call(this, m, u, ...rest);
    };
    XMLHttpRequest.prototype.send = function(...args) {
      window.__minusPendingNet = (window.__minusPendingNet || 0) + 1;
      this.addEventListener('loadend', () => {
        window.__minusPendingNet = Math.max(0, (window.__minusPendingNet || 1) - 1);
        if (this.status >= 400 || this.status === 0) {
          pushLog(window.__minusNetLog, { kind: 'xhr', status: this.status, url: this.__minusUrl || '', ts: Date.now() });
        }
      }, { once: true });
      return origSend.apply(this, args);
    };
  }

  // Alt link önizleme çubuğu (hover tooltip)
  if (!window.__minusLinkPreviewInit) {
    window.__minusLinkPreviewInit = true;
    let tip = null;
    const ensureTip = () => {
      if (tip) return tip;
      tip = document.createElement('div');
      tip.style.cssText = 'position:fixed;left:8px;bottom:8px;max-width:68vw;padding:3px 8px;border-radius:6px;background:rgba(16,17,23,0.88);color:#e4e4e7;border:1px solid rgba(255,255,255,0.14);font:11px/1.35 ui-monospace,monospace;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;z-index:2147483646;pointer-events:none;display:none;backdrop-filter:blur(8px);';
      (document.body || document.documentElement).appendChild(tip);
      return tip;
    };
    document.addEventListener('mouseover', (e) => {
      const a = e.target?.closest?.('a[href]');
      if (a && a.href) {
        const el = ensureTip();
        el.textContent = a.href;
        el.style.display = 'block';
      }
    }, true);
    document.addEventListener('mouseout', (e) => {
      const a = e.target?.closest?.('a[href]');
      if (a && tip) tip.style.display = 'none';
    }, true);
  }

  const EXACT_SELECTORS = [
    '#onetrust-reject-all-handler',
    '#CybotCookiebotDialogBodyButtonDecline',
    '#didomi-notice-disagree-button',
    '.didomi-continue-without-agreeing'
  ];
  const CONSENT_SCOPES = '#onetrust-consent-sdk, #CybotCookiebotDialog, #didomi-host, .qc-cmp2-container, [id*="cookie" i], [class*="cookie" i], [id*="consent" i], [class*="consent" i], [aria-label*="cookie" i]';
  const SCOPED_REJECT_SELECTORS = [
    'button[id*="reject" i]',
    'button[aria-label*="Reject all" i]',
    'button[aria-label*="Tümünü reddet" i]',
    'button[aria-label*="Reddet" i]'
  ];
  const HIDE_CONTAINERS = [
    '#onetrust-consent-sdk',
    '#CybotCookiebotDialog',
    '#didomi-host',
    '.qc-cmp2-container',
    '[id*="cookie-banner" i]',
    '[class*="cookie-banner" i]',
    '[id*="cookie-consent" i]',
    '[class*="cookie-consent" i]',
    '[aria-label*="cookie" i][role="dialog"]',
    'ins.adsbygoogle',
    '[id*="ad-banner" i]',
    '[class*="ad-slot" i]',
    '[class*="newsletter-modal" i]'
  ];
  let tries = 0;
  const sweep = () => {
    tries++;
    for (const sel of EXACT_SELECTORS) {
      const btn = document.querySelector(sel);
      if (btn && btn.offsetParent !== null) {
        try { btn.click(); return; } catch {}
      }
    }
    const scopes = document.querySelectorAll(CONSENT_SCOPES);
    for (const scope of scopes) {
      for (const sel of SCOPED_REJECT_SELECTORS) {
        const btn = scope.querySelector(sel);
        if (btn && btn.offsetParent !== null) {
          try { btn.click(); return; } catch {}
        }
      }
    }
    if (tries >= 3) {
      for (const sel of HIDE_CONTAINERS) {
        document.querySelectorAll(sel).forEach((el) => {
          if (el && el.style) el.style.setProperty('display', 'none', 'important');
        });
      }
    }
  };
  const run = () => {
    sweep();
    setTimeout(sweep, 600);
    setTimeout(sweep, 1600);
    setTimeout(sweep, 3200);
  };
  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', run, { once: true });
  } else {
    run();
  }
})();
"#;

#[derive(Debug, Clone)]
pub enum WindowCmd {
    SetBrowserLayout {
        visible: bool,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    },
    BrowserNavigate(String),
    BrowserHome,
    BrowserBack,
    BrowserForward,
    BrowserReload,
    BrowserEval {
        tab_id: Option<u32>,
        expected_origin: Option<String>,
        script: String,
    },
    BrowserNewTab(String),
    BrowserSwitchTab(u32),
    BrowserCloseTab(u32),
    /// Sayfaların yakınlığı, yüzde.
    BrowserZoom(u32),
    TabNavigated { id: u32, url: String },
    /// Pencere çerçevesi ve sitelerin renk tercihi Minus'un temasına uyar.
    SetTheme { light: bool },
    FocusWindow,
    /// Model bu sohbette bilgisayarı kullanmaya başladı.
    PcUse { sid: String },
    PcPanel(super::PanelAsk),
    /// Ana görünümün tarayıcı süreci öldü.
    ViewLost,
    /// Uzun süredir kapalı duran tarayıcı panelinin sayfalarını bellekten atar.
    TrimBrowser,
}

/// Sekmenin adı ve yüklenme durumu burada tutulmaz; onların tek yeri `TabSummary` listesidir.
pub(super) struct NativeTab {
    pub(super) id: u32,
    pub(super) url: String,
    /// Henüz açılmamış ya da bellekten atılmış sekmede yoktur; sekme seçilince kurulur.
    pub(super) webview: Option<wry::WebView>,
    pub(super) downloads: std::rc::Rc<std::cell::Cell<u32>>,
    /// Kişi bu sayfaya bir şey yazdı; yazdığı kaybolmasın diye sayfa bellekten atılmaz.
    pub(super) typed: std::rc::Rc<std::cell::Cell<bool>>,
}

#[derive(Clone, Debug)]
struct TabSummary {
    pub(super) id: u32,
    pub(super) url: String,
    pub(super) title: String,
    pub(super) loading: bool,
}

fn tabs_persist_path() -> std::path::PathBuf {
    super::store_dir().join("browser_tabs.json")
}

pub(super) fn load_saved_tabs_from_disk() -> (usize, Vec<String>) {
    let p = tabs_persist_path();
    let Ok(raw) = std::fs::read_to_string(&p) else {
        return (0, Vec::new());
    };
    let v: Value = match serde_json::from_str(&raw) {
        Ok(val) => val,
        Err(e) => {
            eprintln!("[minus-window] browser_tabs.json bozuk ({}): {e}", p.display());
            return (0, Vec::new());
        }
    };
    let active_idx = v.get("active_idx").and_then(|x| x.as_u64()).unwrap_or(0) as usize;
    let urls: Vec<String> = v
        .get("urls")
        .and_then(|x| x.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|u| u.as_str().map(str::trim))
                .filter(|u| minus_browser::is_safe_browser_navigation_url(u).is_ok())
                .take(12)
                .map(ToString::to_string)
                .collect()
        })
        .unwrap_or_default();
    (active_idx, urls)
}

/// Açılacak sekmeler ve etkin olanın sırası. İstenen sayfa kayıtlı sekmelerin yanına eklenir, zaten açıksa o seçilir.
pub(super) fn first_tabs(saved: (usize, Vec<String>), requested: Option<&str>, fallback: String, max: usize) -> (usize, Vec<String>) {
    let (active, mut urls) = saved;
    if let Some(url) = requested {
        if let Some(open) = urls.iter().position(|u| u == url) {
            return (open, urls);
        }
        urls.truncate(max.saturating_sub(1));
        urls.push(url.to_string());
        return (urls.len() - 1, urls);
    }
    if urls.is_empty() {
        urls.push(fallback);
    }
    (active.min(urls.len() - 1), urls)
}

fn save_tabs_to_disk(active_id: u32, list: &[TabSummary]) {
    if list.is_empty() {
        return;
    }
    let active_idx = list.iter().position(|t| t.id == active_id).unwrap_or(0);
    let urls: Vec<&str> = list.iter().map(|t| t.url.as_str()).collect();
    let payload = json!({ "active_idx": active_idx, "urls": urls });
    let path = tabs_persist_path();
    if let Err(e) = minus_core::write_atomic(&path, payload.to_string().as_bytes()) {
        eprintln!("[minus-window] {} yazılamadı: {e}", path.display());
    }
}

pub(super) fn window_proxy_store() -> &'static Mutex<Option<tao::event_loop::EventLoopProxy<WindowCmd>>> {
    static PROXY: OnceLock<Mutex<Option<tao::event_loop::EventLoopProxy<WindowCmd>>>> =
        OnceLock::new();
    PROXY.get_or_init(|| Mutex::new(None))
}

fn native_browser_url_store() -> &'static Mutex<String> {
    static URL: OnceLock<Mutex<String>> = OnceLock::new();
    URL.get_or_init(|| Mutex::new(default_home_url()))
}

fn native_tabs_snapshot_store() -> &'static Mutex<(u32, Vec<TabSummary>)> {
    static TABS: OnceLock<Mutex<(u32, Vec<TabSummary>)>> = OnceLock::new();
    TABS.get_or_init(|| Mutex::new((0, Vec::new())))
}

static NATIVE_BROWSER_VISIBLE: AtomicBool = AtomicBool::new(false);

/// Tarayıcının başlangıç sayfası mı. O sayfayı arayüz kendisi çizer; yerel pencere gizli kalır.
pub fn is_home_url(url: &str) -> bool {
    let low = url.trim().to_ascii_lowercase();
    let port = crate::server::actual_web_port().unwrap_or(8765);
    ["127.0.0.1", "localhost"].iter().any(|host| {
        low.strip_prefix(&format!("http://{host}:{port}/browser-home"))
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '?', '#']))
    })
}

pub(super) fn short_title_from_url(url: &str) -> String {
    if is_home_url(url) {
        return "Yeni Sekme".to_string();
    }
    let trimmed = url.trim();
    let trimmed = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed);
    let trimmed = trimmed.strip_prefix("www.").unwrap_or(trimmed);
    let lower = trimmed.to_ascii_lowercase();
    if let Some(q_idx) = lower.find("?q=").or_else(|| lower.find("&q=")) {
        let after = &trimmed[q_idx + 3..];
        let raw_q = after.split('&').next().unwrap_or("");
        let plus_fixed = raw_q.replace('+', " ");
        let decoded = percent_encoding::percent_decode_str(&plus_fixed)
            .decode_utf8_lossy()
            .into_owned();
        if !decoded.trim().is_empty() {
            return format!("Ara: {}", decoded.trim().chars().take(18).collect::<String>());
        }
    }
    let without_query = trimmed.split(['?', '#']).next().unwrap_or(trimmed);
    let mut parts = without_query.splitn(2, '/');
    let host = parts.next().unwrap_or("Sekme");
    let rest = parts.next().unwrap_or("").trim_end_matches('/');
    if host.is_empty() {
        "Yeni Sekme".to_string()
    } else if !rest.is_empty() {
        format!("{host}/{rest}").chars().take(24).collect()
    } else {
        host.chars().take(24).collect()
    }
}

pub(super) fn is_main_minus_ui_url(url: &str) -> bool {
    let trimmed = url.trim().to_ascii_lowercase();
    let port = crate::server::actual_web_port().unwrap_or(8765);
    let matches_origin = |prefix: &str| -> bool {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            rest.is_empty() || rest.starts_with('/') || rest.starts_with('?') || rest.starts_with('#')
        } else {
            false
        }
    };
    let prefix_ip = minus_core::local_url(port);
    let prefix_lh = format!("http://localhost:{port}");
    !is_home_url(url) && (matches_origin(&prefix_ip) || matches_origin(&prefix_lh))
}

pub(super) fn set_native_browser_url(url: &str) {
    let trimmed = url.trim();
    if trimmed.is_empty() || is_main_minus_ui_url(trimmed) {
        return;
    }
    if let Ok(mut g) = native_browser_url_store().lock() {
        *g = trimmed.to_string();
    }
}

pub(super) fn update_tab_url_in_snapshot(tab_id: u32, url: &str) {
    let trimmed = url.trim();
    if trimmed.is_empty() || is_main_minus_ui_url(trimmed) {
        return;
    }
    let mut is_active = false;
    if let Ok(mut g) = native_tabs_snapshot_store().lock() {
        let active_id = g.0;
        is_active = active_id == tab_id;
        if let Some(t) = g.1.iter_mut().find(|x| x.id == tab_id) {
            if t.url != trimmed {
                t.title = short_title_from_url(trimmed);
            }
            t.url = trimmed.to_string();
        }
    }
    if is_active {
        set_native_browser_url(trimmed);
    }
}

pub(super) fn set_tab_loading_in_snapshot(tab_id: u32, loading: bool) {
    if let Ok(mut g) = native_tabs_snapshot_store().lock()
        && let Some(t) = g.1.iter_mut().find(|x| x.id == tab_id) {
            t.loading = loading;
        }
}

/// Sayfanın kendi adını sekmeye yazar. Ad boşsa ya da başlangıç sayfasıysa adresten türeyen ad kalır.
pub(super) fn set_tab_title_in_snapshot(tab_id: u32, title: &str) {
    let title: String = title.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(80).collect();
    if title.is_empty() {
        return;
    }
    if let Ok(mut g) = native_tabs_snapshot_store().lock()
        && let Some(t) = g.1.iter_mut().find(|x| x.id == tab_id)
        && !is_home_url(&t.url)
    {
        t.title = title;
    }
}

/// Aynı sayfada kalan sekmenin adını ve yüklenme durumunu korur, adresi değişeni yeniden kurar.
fn summarize(previous: &[TabSummary], id: u32, url: &str, loaded: bool) -> TabSummary {
    previous
        .iter()
        .find(|t| t.id == id && t.url == url)
        .cloned()
        .map(|t| TabSummary { loading: t.loading && loaded, ..t })
        .unwrap_or_else(|| TabSummary {
            id,
            url: url.to_string(),
            title: short_title_from_url(url),
            loading: loaded && !is_home_url(url),
        })
}

pub(super) fn sync_tabs_snapshot(active_id: u32, tabs: &[NativeTab]) {
    let active_url = tabs.iter().find(|t| t.id == active_id).map(|t| t.url.clone());
    if let Ok(mut g) = native_tabs_snapshot_store().lock() {
        let list: Vec<TabSummary> = tabs.iter().map(|t| summarize(&g.1, t.id, &t.url, t.webview.is_some())).collect();
        save_tabs_to_disk(active_id, &list);
        *g = (active_id, list);
    }
    if let Some(u) = active_url {
        set_native_browser_url(&u);
    }
}

pub fn native_browser_url() -> String {
    native_browser_url_store()
        .lock()
        .map(|g| g.clone())
        .unwrap_or_else(|_| DEFAULT_HOME_URL.to_string())
}

pub fn native_browser_visible() -> bool {
    NATIVE_BROWSER_VISIBLE.load(Ordering::Relaxed)
}

pub fn native_browser_tabs_json() -> (u32, Vec<Value>) {
    if let Ok(g) = native_tabs_snapshot_store().lock() {
        let active_id = g.0;
        let arr = g
            .1
            .iter()
            .map(|t| {
                json!({
                    "id": t.id,
                    "url": t.url,
                    "title": t.title,
                    "loading": t.loading,
                    "active": t.id == active_id
                })
            })
            .collect();
        return (active_id, arr);
    }
    (0, Vec::new())
}

pub fn send_window_cmd(cmd: WindowCmd) -> bool {
    if let WindowCmd::BrowserNavigate(ref u) = cmd {
        if minus_browser::is_safe_browser_navigation_url(u).is_err() {
            return false;
        }
        set_native_browser_url(u);
    }
    if let WindowCmd::BrowserHome = cmd {
        set_native_browser_url(&default_home_url());
    }
    if let WindowCmd::SetBrowserLayout { visible, .. } = cmd {
        NATIVE_BROWSER_VISIBLE.store(visible, Ordering::Relaxed);
    }
    if let Ok(g) = window_proxy_store().lock()
        && let Some(ref proxy) = *g {
            return proxy.send_event(cmd).is_ok();
        }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_opened_before_the_panel_joins_the_saved_tabs() {
        let saved = || (1, vec!["https://a.test/".to_string(), "https://b.test/".to_string()]);
        let home = || "http://127.0.0.1:8765/browser-home".to_string();
        assert_eq!(first_tabs(saved(), None, home(), 10), saved());
        assert_eq!(first_tabs(saved(), Some("https://c.test/"), home(), 10), (2, vec!["https://a.test/".into(), "https://b.test/".into(), "https://c.test/".into()]));
        assert_eq!(first_tabs(saved(), Some("https://a.test/"), home(), 10).0, 0);
        assert_eq!(first_tabs(saved(), Some("https://c.test/"), home(), 2).1, ["https://a.test/", "https://c.test/"]);
        assert_eq!(first_tabs((3, vec![]), None, home(), 10), (0, vec![home()]));
    }

    #[test]
    fn summarize_keeps_title_and_loading_only_while_the_page_is_the_same() {
        let old = [TabSummary { id: 3, url: "https://a.test/".into(), title: "A sitesi".into(), loading: false }];
        let same = summarize(&old, 3, "https://a.test/", true);
        assert_eq!((same.title.as_str(), same.loading), ("A sitesi", false));
        let moved = summarize(&old, 3, "https://b.test/", true);
        assert_eq!((moved.title.as_str(), moved.loading), ("b.test", true));
        assert!(!summarize(&old, 4, DEFAULT_HOME_URL, true).loading);
        assert!(!summarize(&old, 4, "https://c.test/", false).loading);
    }

    #[test]
    fn short_title_from_url_decodes_utf8_turkish_query() {
        let u = format!("{}{}", "https://duckduckgo", ".com/?q=t%C3%BCrk%C3%A7e+%C3%B6rnek&ia=web");
        assert_eq!(short_title_from_url(&u), "Ara: türkçe örnek");
        assert_eq!(short_title_from_url(DEFAULT_HOME_URL), "Yeni Sekme");
        assert!(is_home_url(DEFAULT_HOME_URL) && is_home_url("http://localhost:8765/browser-home?x=1"));
        assert!(!is_home_url("http://127.0.0.1:8765/browser-homes") && !is_home_url("https://example.com/browser-home"));
        let host_url = format!("{}{}", "https://www.", "ornek.local/rehber");
        assert_eq!(short_title_from_url(&host_url), "ornek.local/rehber");
        assert_eq!(short_title_from_url(""), "Yeni Sekme");
    }

    #[test]
    fn browser_navigate_rejects_unsafe_url_before_updating_state() {
        set_native_browser_url("https://example.com/safe");
        let before = native_browser_url();
        assert!(!send_window_cmd(WindowCmd::BrowserNavigate("javascript:alert(1)".to_string())));
        assert!(!send_window_cmd(WindowCmd::BrowserNavigate("file:///C:/Windows/win.ini".to_string())));
        assert!(!send_window_cmd(WindowCmd::BrowserNavigate("http://169.254.169.254/latest/meta-data".to_string())));
        assert_eq!(native_browser_url(), before);
    }

    #[test]
    fn cookie_consent_js_has_no_accept_all_selectors() {
        assert!(!COOKIE_CONSENT_AUTO_DISMISS_JS.contains("onetrust-accept-btn-handler"));
        assert!(!COOKIE_CONSENT_AUTO_DISMISS_JS.contains("AllowAll"));
        assert!(!COOKIE_CONSENT_AUTO_DISMISS_JS.contains("consent.google"));
        assert!(COOKIE_CONSENT_AUTO_DISMISS_JS.contains("onetrust-reject-all-handler"));
    }
}

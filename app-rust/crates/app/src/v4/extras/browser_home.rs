use axum::response::{Html, IntoResponse};

const START_PAGE_HTML: &str = r#"<!doctype html>
<html lang="tr" data-theme="dark">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width,initial-scale=1" />
<title>Yeni Sekme — Minus Tarayıcı</title>
<link rel="icon" type="image/png" href="/assets/minus-favicon.png?v=6" />
<style>
  :root {
    --bg: #0b0c11;
    --surface: rgba(22, 24, 34, 0.72);
    --surface-hover: rgba(32, 35, 48, 0.88);
    --elevated: rgba(28, 31, 44, 0.86);
    --border: rgba(255, 255, 255, 0.09);
    --border-strong: rgba(255, 255, 255, 0.17);
    --text: #f4f5f8;
    --text-sec: #b4bac9;
    --muted: #7c8399;
    --accent: #6c8bff;
    --accent-2: #56b4e9;
    --accent-soft: rgba(108, 139, 255, 0.14);
    --shadow: 0 24px 60px -18px rgba(0, 0, 0, 0.72);
  }
  [data-theme="light"] {
    --bg: #f5f4f0;
    --surface: rgba(255, 255, 255, 0.84);
    --surface-hover: rgba(255, 255, 255, 0.98);
    --elevated: rgba(255, 255, 255, 0.94);
    --border: rgba(24, 24, 27, 0.09);
    --border-strong: rgba(24, 24, 27, 0.16);
    --text: #16171d;
    --text-sec: #4b5060;
    --muted: #717688;
    --accent: #4c6ef5;
    --accent-2: #1d7fb8;
    --accent-soft: rgba(76, 110, 245, 0.11);
    --shadow: 0 20px 50px -18px rgba(24, 24, 27, 0.14);
  }
  * { box-sizing: border-box; margin: 0; padding: 0; }
  body {
    min-height: 100vh;
    font-family: "Inter", "Segoe UI", system-ui, -apple-system, sans-serif;
    background: var(--bg);
    background-image:
      radial-gradient(60% 45% at 50% 10%, rgba(108, 139, 255, 0.16) 0%, transparent 70%),
      radial-gradient(45% 38% at 85% 88%, rgba(86, 180, 233, 0.10) 0%, transparent 72%),
      radial-gradient(40% 35% at 12% 82%, rgba(155, 138, 251, 0.09) 0%, transparent 72%);
    color: var(--text);
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 32px 20px;
    -webkit-font-smoothing: antialiased;
  }
  .wrap {
    width: 100%;
    max-width: 540px;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 24px;
  }
  .brand {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 12px;
    text-align: center;
  }
  .emblem {
    width: 56px;
    height: 56px;
    border-radius: 16px;
    background: linear-gradient(145deg, #0d2b22 0%, #091d17 100%);
    border: 1px solid rgba(212,175,55,0.48);
    box-shadow: inset 0 1px 0 rgba(255,255,255,0.20), 0 14px 30px -8px rgba(16,185,129,0.42);
    overflow: hidden;
    display: grid;
    place-items: center;
  }
  .emblem img {
    width: 100%;
    height: 100%;
    padding: 4px;
    object-fit: contain;
    display: block;
  }
  .brand h1 {
    font-size: 21px;
    font-weight: 650;
    letter-spacing: -0.025em;
  }
  .brand p {
    font-size: 12.5px;
    color: var(--muted);
    margin-top: -6px;
  }
  .search-card {
    width: 100%;
    background: var(--surface);
    border: 1px solid var(--border-strong);
    border-radius: 20px;
    padding: 10px;
    backdrop-filter: blur(20px) saturate(140%);
    box-shadow: inset 0 1px 0 rgba(255,255,255,0.10), var(--shadow);
    display: flex;
    flex-direction: column;
    gap: 8px;
    transition: border-color 160ms ease, box-shadow 160ms ease;
  }
  .search-card:focus-within {
    border-color: var(--accent);
    box-shadow: inset 0 1px 0 rgba(255,255,255,0.14), 0 0 0 3px var(--accent-soft), var(--shadow);
  }
  .search-row {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 2px 2px 2px 8px;
  }
  .search-row svg { color: var(--muted); flex-shrink: 0; }
  .search-row input {
    flex: 1;
    min-width: 0;
    background: transparent;
    border: none;
    outline: none;
    color: var(--text);
    font-size: 14px;
    height: 36px;
  }
  .search-row input::placeholder { color: var(--muted); }
  .go-btn {
    height: 34px;
    padding: 0 15px;
    border-radius: 12px;
    border: 1px solid rgba(255,255,255,0.18);
    background: linear-gradient(180deg, #7492ff 0%, #4c6ef5 100%);
    color: #fff;
    font-size: 12.5px;
    font-weight: 600;
    cursor: pointer;
    box-shadow: inset 0 1px 0 rgba(255,255,255,0.28), 0 4px 12px -3px rgba(76,110,245,0.55);
    transition: filter 140ms ease, transform 140ms ease;
  }
  .go-btn:hover { filter: brightness(1.08); }
  .go-btn:active { transform: scale(0.97); }
  .engines {
    display: flex;
    align-items: center;
    gap: 5px;
    padding-top: 6px;
    border-top: 1px solid var(--border);
    flex-wrap: wrap;
  }
  .eng-lbl {
    font-size: 10.5px;
    color: var(--muted);
    margin: 0 4px 0 6px;
  }
  .eng-btn {
    border: 1px solid transparent;
    background: transparent;
    color: var(--text-sec);
    padding: 4px 10px;
    border-radius: 8px;
    font-size: 11.5px;
    font-weight: 500;
    cursor: pointer;
    transition: 140ms ease;
  }
  .eng-btn:hover { background: var(--surface-hover); color: var(--text); }
  .eng-btn.active {
    background: var(--accent-soft);
    border-color: rgba(108,139,255,0.34);
    color: var(--text);
    font-weight: 600;
  }
  .sec-head {
    width: 100%;
    display: flex;
    align-items: center;
    justify-content: space-between;
    font-size: 11px;
    font-weight: 600;
    letter-spacing: 0.06em;
    text-transform: uppercase;
    color: var(--muted);
    margin-bottom: -14px;
    padding: 0 2px;
  }
  .grid {
    width: 100%;
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 10px;
  }
  @media (min-width: 520px) {
    .grid.four { grid-template-columns: repeat(4, minmax(0, 1fr)); }
  }
  .tile {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 12px 13px;
    border-radius: 14px;
    background: var(--surface);
    border: 1px solid var(--border);
    box-shadow: inset 0 1px 0 rgba(255,255,255,0.06);
    color: var(--text);
    text-decoration: none;
    transition: 150ms ease;
    overflow: hidden;
  }
  .tile:hover {
    background: var(--surface-hover);
    border-color: var(--border-strong);
    transform: translateY(-2px);
    box-shadow: inset 0 1px 0 rgba(255,255,255,0.12), 0 10px 24px -10px rgba(0,0,0,0.45);
  }
  .tile-top { display: flex; align-items: center; gap: 8px; }
  .tile-ico {
    width: 26px; height: 26px; border-radius: 8px;
    background: var(--elevated); border: 1px solid var(--border);
    display: grid; place-items: center; flex-shrink: 0;
  }
  .tile-ico img { width: 15px; height: 15px; border-radius: 3px; }
  .tile-name { font-size: 12.5px; font-weight: 600; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .tile-host { font-size: 10.5px; color: var(--muted); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
</style>
</head>
<body>
  <div class="wrap">
    <div class="brand">
      <div class="emblem">
        <img src="/assets/minus-logo.png?v=6" alt="Minus" />
      </div>
      <h1>Minus Tarayıcı</h1>
      <p>Hızlı arama, canlı ajan kontrolü ve reklamsız gezinme</p>
    </div>

    <form class="search-card" id="form">
      <div class="search-row">
        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="11" cy="11" r="8"/><path d="m21 21-4.3-4.3"/></svg>
        <input id="q" type="text" placeholder="DuckDuckGo'da ara veya URL yaz..." autofocus />
        <button class="go-btn" type="submit">Git</button>
      </div>
      <div class="engines" id="engines">
        <span class="eng-lbl">Motor:</span>
      </div>
    </form>

    <div class="sec-head" id="bmTitle" style="display:none"><span>Yer İmleri</span></div>
    <div class="grid" id="bmGrid" style="display:none"></div>

    <div class="sec-head"><span>Hızlı Erişim</span></div>
    <div class="grid four" id="quickGrid"></div>
  </div>
<script nonce="__CSP_NONCE__">
(() => {
  const theme = localStorage.getItem('jarvis-theme') || 'dark';
  document.documentElement.setAttribute('data-theme', theme);
  window.addEventListener('storage', (e) => {
    if (e.key === 'jarvis-theme' && e.newValue) {
      document.documentElement.setAttribute('data-theme', e.newValue);
    }
  });

  const ENGINES = {
    ddg: { label: 'DuckDuckGo', url: 'https://duckduckgo.com/?q=' },
    google: { label: 'Google', url: 'https://www.google.com/search?q=' },
    github: { label: 'GitHub', url: 'https://github.com/search?q=' },
    youtube: { label: 'YouTube', url: 'https://www.youtube.com/results?search_query=' }
  };
  let eng = localStorage.getItem('minus-search-engine') || localStorage.getItem('jarvis-search-engine') || 'ddg';
  if (!ENGINES[eng]) eng = 'ddg';

  const engWrap = document.getElementById('engines');
  const qInput = document.getElementById('q');
  const renderEngines = () => {
    engWrap.querySelectorAll('.eng-btn').forEach(b => b.remove());
    for (const [k, v] of Object.entries(ENGINES)) {
      const b = document.createElement('button');
      b.type = 'button';
      b.className = 'eng-btn' + (k === eng ? ' active' : '');
      b.textContent = v.label;
      b.onclick = () => {
        eng = k;
        localStorage.setItem('minus-search-engine', k);
        renderEngines();
        qInput.focus();
      };
      engWrap.appendChild(b);
    }
    qInput.placeholder = `${ENGINES[eng].label}'da ara veya URL yaz...`;
  };
  renderEngines();

  const isBlockedInternalHost = (h) => {
    const clean = String(h || '').toLowerCase().replace(/^\[|\]$/g, '');
    if (!clean || clean === 'localhost' || clean.endsWith('.localhost') || clean.endsWith('.local') || clean.endsWith('.internal')) return true;
    if (clean === '::1' || clean === '0:0:0:0:0:0:0:1' || clean.startsWith('fe80:') || clean.startsWith('fc') || clean.startsWith('fd')) return true;
    if (/^(127\.|10\.|169\.254\.|0\.|192\.168\.)/.test(clean)) return true;
    const m = /^172\.(\d+)\./.exec(clean);
    if (m && Number(m[1]) >= 16 && Number(m[1]) <= 31) return true;
    return false;
  };

  document.getElementById('form').onsubmit = (e) => {
    e.preventDefault();
    const raw = qInput.value.trim();
    if (!raw) return;
    let target = '';
    if (/^https?:\/\//i.test(raw)) { target = raw; }
    else if (raw.includes('.') && !raw.includes(' ')) { target = 'https://' + raw; }
    else { location.href = ENGINES[eng].url + encodeURIComponent(raw); return; }
    try {
      const u = new URL(target);
      if ((u.protocol === 'http:' || u.protocol === 'https:') && !isBlockedInternalHost(u.hostname)) {
        location.href = u.href;
      }
    } catch {}
  };

  const makeTile = (title, url) => {
    let parsed;
    try { parsed = new URL(String(url || '')); } catch { return null; }
    if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') return null;
    if (isBlockedInternalHost(parsed.hostname)) return null;
    const a = document.createElement('a');
    a.className = 'tile';
    a.href = parsed.href;
    const host = parsed.hostname.replace(/^www\./, '') || 'duckduckgo.com';
    const top = document.createElement('div');
    top.className = 'tile-top';
    const ico = document.createElement('div');
    ico.className = 'tile-ico';
    const badge = document.createElement('span');
    badge.style.fontSize = '12px';
    badge.style.fontWeight = '700';
    badge.style.color = 'var(--accent)';
    badge.textContent = (String(title || host).trim().charAt(0) || '•').toUpperCase();
    ico.appendChild(badge);
    const name = document.createElement('span');
    name.className = 'tile-name';
    name.textContent = title || host;
    top.appendChild(ico);
    top.appendChild(name);
    const sub = document.createElement('div');
    sub.className = 'tile-host';
    sub.textContent = host;
    a.appendChild(top);
    a.appendChild(sub);
    return a;
  };

  try {
    const bms = JSON.parse(localStorage.getItem('minus-browser-bookmarks') || '[]');
    if (Array.isArray(bms) && bms.length > 0) {
      const g = document.getElementById('bmGrid');
      let added = 0;
      for (const b of bms.slice(0, 6)) {
        const tile = makeTile(b?.title, b?.url);
        if (tile) { g.appendChild(tile); added++; }
      }
      if (added > 0) {
        document.getElementById('bmTitle').style.display = 'flex';
        g.style.display = 'grid';
      }
    }
  } catch {}

  const quick = [
    ['DuckDuckGo', 'https://duckduckgo.com'],
    ['Google', 'https://www.google.com'],
    ['GitHub', 'https://github.com'],
    ['YouTube', 'https://www.youtube.com']
  ];
  const qg = document.getElementById('quickGrid');
  for (const [t, u] of quick) qg.appendChild(makeTile(t, u));
})();
</script>
</body>
</html>
"#;

fn generate_csp_nonce() -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::BuildHasher;
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(1);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let a = RandomState::new().hash_one((n, minus_core::now_ms()));
    let b = RandomState::new().hash_one((n.wrapping_mul(0x9E37_79B9_7F4A_7C15), std::process::id()));
    format!("{a:016x}{b:016x}")
}

fn render_browser_home_parts() -> (String, String) {
    let nonce = generate_csp_nonce();
    let csp = format!(
        "default-src 'none'; style-src 'unsafe-inline'; script-src 'nonce-{nonce}'; img-src 'self' data:; connect-src 'none'; form-action 'none'; object-src 'none'; frame-ancestors 'none'; base-uri 'none'"
    );
    let html = START_PAGE_HTML.replace("__CSP_NONCE__", &nonce);
    (csp, html)
}

pub async fn api_browser_home_page() -> impl IntoResponse {
    let (csp, html) = render_browser_home_parts();
    (
        [
            (axum::http::header::CONTENT_SECURITY_POLICY, csp),
            (axum::http::header::X_FRAME_OPTIONS, "DENY".to_string()),
            (axum::http::header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
            (axum::http::header::REFERRER_POLICY, "no-referrer".to_string()),
        ],
        Html(html),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_home_uses_per_request_script_nonce_and_no_external_favicons() {
        let (csp1, html1) = render_browser_home_parts();
        let (csp2, html2) = render_browser_home_parts();
        assert_ne!(csp1, csp2);
        assert!(csp1.contains("img-src 'self' data:;"));
        assert!(!csp1.contains("script-src 'unsafe-inline'"));
        assert!(!csp1.contains("google.com"));
        assert!(!html1.contains("google.com/s2/favicons"));
        assert!(!html1.contains("__CSP_NONCE__"));
        assert!(html2.contains("<script nonce=\""));
    }
}

//! Sayfa açma, okuma ve bekleme eylemleri.

use super::*;

pub(super) fn browser_navigate_tool(ws_url: &str, args: &Value) -> Result<Value, String> {
    let raw = args
        .get("url")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    if raw.is_empty() {
        return Err("url gerekli".into());
    }
    let url = if !raw.contains("://") && !raw.eq_ignore_ascii_case("about:blank") {
        format!("https://{raw}")
    } else {
        raw.to_string()
    };
    crate::is_safe_browser_navigation_url(&url)?;
    crate::WebAccessPolicy::for_public_web().check_url(&url)?;
    let nav_res = cdp_dispatch_action(ws_url, "navigate", &json!({ "url": url }))?;
    let _ = eval_js(ws_url, "window.__minusWaitIdle ? window.__minusWaitIdle(240, 2000) : true");
    if let Ok(Value::String(final_url)) = eval_js(ws_url, "location.href")
        && !final_url.is_empty()
        && !final_url.eq_ignore_ascii_case("about:blank")
        && (crate::is_safe_browser_navigation_url(&final_url).is_err()
            || crate::WebAccessPolicy::for_public_web().check_url(&final_url).is_err())
    {
        let _ = cdp_dispatch_action(ws_url, "navigate", &json!({ "url": "about:blank" }));
        return Err(format!("Yönlendirme sonrası URL güvenlik politikasını ihlal etti: {final_url}"));
    }
    Ok(nav_res)
}

pub(super) fn browser_snapshot_tool(ws_url: &str) -> Result<Value, String> {
    let js = r#"(async () => {
        if (window.__minusWaitIdle) { try { await window.__minusWaitIdle(180, 1400); } catch {} }
        const text = (document.body?.innerText || '').replace(/\s+\n/g, '\n').trim().slice(0, 5500);
        const selection = (window.getSelection?.()?.toString() || '').trim().slice(0, 1800);
        const q = 'a[href], button, input:not([type="hidden"]), textarea, select, [contenteditable="true"], [role="button"], [role="link"]';
        const allNodes = [];
        const walk = (root) => {
          try {
            root.querySelectorAll('[data-minus-ref]').forEach(el => el.removeAttribute('data-minus-ref'));
            root.querySelectorAll(q).forEach(el => allNodes.push(el));
            root.querySelectorAll('*').forEach(el => { if (el.shadowRoot) walk(el.shadowRoot); });
          } catch {}
        };
        walk(document);
        const elements = [];
        const seen = new Set();
        const sigCounts = new Map();
        const isSensitiveField = (el) => {
          const t = String(el.type || '').toLowerCase();
          const ac = String(el.getAttribute?.('autocomplete') || '').toLowerCase();
          return t === 'password' || ac.split(/\s+/).some(tok => tok.startsWith('cc-'));
        };
        for (const el of allNodes) {
          if (seen.has(el)) continue;
          seen.add(el);
          const r = el.getBoundingClientRect();
          if (r.width < 2 || r.height < 2) continue;
          const st = getComputedStyle(el);
          if (st.visibility === 'hidden' || st.display === 'none') continue;
          const tag = el.tagName.toLowerCase();
          const sensitive = isSensitiveField(el);
          const rawLabel = (
            el.innerText || (sensitive ? '[MASKED]' : el.value) || el.placeholder ||
            el.getAttribute('aria-label') || el.title || el.name || el.id || ''
          ).replace(/\s+/g, ' ').trim().slice(0, 72);
          const label = sensitive && el.value ? '[MASKED]' : rawLabel;
          if (!label && tag === 'a') continue;
          const sig = `${tag}:${String(el.className || '').slice(0, 32)}`;
          const sc = (sigCounts.get(sig) || 0) + 1;
          sigCounts.set(sig, sc);
          if (sc > 12 && tag === 'a') continue;
          const refId = elements.length + 1;
          el.setAttribute('data-minus-ref', String(refId));
          const item = { ref: refId, role: tag === 'a' ? 'link' : (el.getAttribute('role') || tag) };
          if (label) item.text = label;
          if (tag === 'input' || tag === 'textarea' || tag === 'select') {
            item.type = el.type || tag;
            if (sensitive) {
              item.value = '[MASKED]';
            } else if (el.value) {
              item.value = String(el.value).slice(0, 40);
            }
          }
          if (tag === 'a' && el.href) item.href = el.href.slice(0, 120);
          elements.push(item);
          if (elements.length >= 60) break;
        }
        const consoleErrs = (window.__minusConsoleLog || []).filter(x => x.level !== 'warn').slice(-12);
        const netErrs = (window.__minusNetLog || []).slice(-12);
        return { url: location.href, title: document.title, text, selection, console_errors: consoleErrs, net_errors: netErrs, elements };
    })()"#;
    let raw_snap = eval_js(ws_url, js)?;
    Ok(crate::redact_json_value(&raw_snap))
}

pub(super) fn browser_wait_for_tool(ws_url: &str, args: &Value) -> Result<Value, String> {
    let text = args.get("text").and_then(|v| v.as_str()).unwrap_or("").trim();
    let sel = args.get("selector").and_then(|v| v.as_str()).unwrap_or("").trim();
    let timeout_ms = args.get("timeout_ms").and_then(|v| v.as_u64()).unwrap_or(5000).clamp(200, 15000);
    if text.is_empty() && sel.is_empty() {
        std::thread::sleep(std::time::Duration::from_millis(timeout_ms.min(3000)));
        return Ok(json!({ "ok": true, "waited_ms": timeout_ms.min(3000) }));
    }
    let txt_js = serde_json::to_string(text).unwrap_or_else(|_| "\"\"".into());
    let sel_js = serde_json::to_string(sel).unwrap_or_else(|_| "\"\"".into());
    let js = format!(
        r#"(async () => {{
            const wantTxt = {txt_js}.toLocaleLowerCase('tr-TR');
            const wantSel = {sel_js};
            const deadline = Date.now() + {timeout_ms};
            while (Date.now() < deadline) {{
                let selOk = !wantSel;
                if (wantSel) {{ try {{ selOk = Boolean(document.querySelector(wantSel)); }} catch {{ return {{ ok: false, error: 'Geçersiz CSS seçicisi' }}; }} }}
                const txtOk = !wantTxt || (document.body?.innerText || '').toLocaleLowerCase('tr-TR').includes(wantTxt);
                if (selOk && txtOk) return {{ ok: true, url: location.href }};
                await new Promise(r => setTimeout(r, 150));
            }}
            return {{ ok: false, timeout: true, url: location.href }};
        }})()"#
    );
    eval_js_timeout(ws_url, &js, Duration::from_millis(timeout_ms.saturating_add(3000)))
}

pub(super) fn browser_scroll_tool(ws_url: &str, args: &Value) -> Result<Value, String> {
    let dy = args.get("deltaY").or_else(|| args.get("y")).and_then(|v| v.as_f64()).unwrap_or(500.0);
    cdp_dispatch_action(ws_url, "scroll", &json!({ "deltaY": dy }))
}

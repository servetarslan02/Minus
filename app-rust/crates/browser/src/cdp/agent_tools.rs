use super::{cdp_dispatch_action, cdp_ws_command, cdp_ws_command_with_timeout};
use serde_json::{json, Value};
use std::time::Duration;

fn parse_numeric_ref_id(args: &Value) -> Result<String, String> {
    let Some(v) = args.get("ref") else {
        return Ok(String::new());
    };
    if let Some(n) = v.as_u64() {
        return Ok(n.to_string());
    }
    if let Some(s) = v.as_str() {
        let cleaned = s.trim().trim_start_matches(['e', 'E', '#']);
        if cleaned.is_empty() {
            return Ok(String::new());
        }
        if cleaned.chars().all(|c| c.is_ascii_digit()) {
            return Ok(cleaned.to_string());
        }
        return Err(format!("Geçersiz ref kimliği (yalnızca sayı kabul edilir): {s}"));
    }
    Err("Geçersiz ref parametresi".into())
}

/// Saf-Rust CDP ajan tarayıcı aracı: Jarvis UI (:8765) sekmesine ASLA dokunmadan
/// doğrudan sağdaki canlı WebView2 tarayıcı sekmesini kontrol eder (sıfır Node.js/Playwright kilidi).
pub fn cdp_run_agent_tool(ws_url: &str, tool: &str, args: &Value) -> Result<Value, String> {
    let eval_js_timeout = |expr: &str, timeout: Duration| -> Result<Value, String> {
        let res = cdp_ws_command_with_timeout(
            ws_url,
            "Runtime.evaluate",
            json!({
                "expression": expr,
                "returnByValue": true,
                "awaitPromise": true
            }),
            timeout,
        )?;
        if let Some(exc) = res.get("exceptionDetails") {
            return Err(format!("JS hatası: {exc}"));
        }
        Ok(res.pointer("/result/value").cloned().unwrap_or(json!(null)))
    };
    let eval_js = |expr: &str| -> Result<Value, String> {
        eval_js_timeout(expr, Duration::from_secs(12))
    };

    match tool {
        "browser_navigate" | "navigate" | "goto" => {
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
            crate::WebAccessPolicy::for_public_web().check_url(&url)?;
            let nav_res = cdp_dispatch_action(ws_url, "navigate", &json!({ "url": url }))?;
            let _ = eval_js("window.__minusWaitIdle ? window.__minusWaitIdle(240, 2000) : true");
            Ok(nav_res)
        }
        "browser_snapshot" | "snapshot" | "read" => {
            let js = r#"(async () => {
                if (window.__minusWaitIdle) { try { await window.__minusWaitIdle(180, 1400); } catch {} }
                const text = (document.body?.innerText || '').replace(/\s+\n/g, '\n').trim().slice(0, 5500);
                const selection = (window.getSelection?.()?.toString() || '').trim().slice(0, 1800);
                const q = 'a[href], button, input:not([type="hidden"]), textarea, select, [role="button"], [role="link"]';
                const allNodes = [];
                const walk = (root) => {
                  try {
                    root.querySelectorAll('[data-jarvis-ref]').forEach(el => el.removeAttribute('data-jarvis-ref'));
                    root.querySelectorAll(q).forEach(el => allNodes.push(el));
                    root.querySelectorAll('*').forEach(el => { if (el.shadowRoot) walk(el.shadowRoot); });
                  } catch {}
                };
                walk(document);
                const elements = [];
                const seen = new Set();
                const sigCounts = new Map();
                for (const el of allNodes) {
                  if (seen.has(el)) continue;
                  seen.add(el);
                  const r = el.getBoundingClientRect();
                  if (r.width < 2 || r.height < 2) continue;
                  const st = getComputedStyle(el);
                  if (st.visibility === 'hidden' || st.display === 'none') continue;
                  const tag = el.tagName.toLowerCase();
                  const label = (
                    el.innerText || el.value || el.placeholder ||
                    el.getAttribute('aria-label') || el.title || el.name || el.id || ''
                  ).replace(/\s+/g, ' ').trim().slice(0, 72);
                  if (!label && tag === 'a') continue;
                  const sig = `${tag}:${String(el.className || '').slice(0, 32)}`;
                  const sc = (sigCounts.get(sig) || 0) + 1;
                  sigCounts.set(sig, sc);
                  if (sc > 12 && tag === 'a') continue;
                  const refId = elements.length + 1;
                  el.setAttribute('data-jarvis-ref', String(refId));
                  const item = { ref: refId, role: tag === 'a' ? 'link' : (el.getAttribute('role') || tag) };
                  if (label) item.text = label;
                  if (tag === 'input' || tag === 'textarea' || tag === 'select') {
                    item.type = el.type || tag;
                    if (el.value) item.value = String(el.value).slice(0, 40);
                  }
                  if (tag === 'a' && el.href) item.href = el.href.slice(0, 120);
                  elements.push(item);
                  if (elements.length >= 60) break;
                }
                const consoleErrs = (window.__jarvisConsoleLog || []).filter(x => x.level !== 'warn').slice(-12);
                const netErrs = (window.__jarvisNetLog || []).slice(-12);
                return { url: location.href, title: document.title, text, selection, console_errors: consoleErrs, net_errors: netErrs, elements };
            })()"#;
            eval_js(js)
        }
        "browser_click" | "click" => {
            if let (Some(x), Some(y)) = (
                args.get("x").and_then(|v| v.as_f64()),
                args.get("y").and_then(|v| v.as_f64()),
            ) {
                return cdp_dispatch_action(ws_url, "click", &json!({ "x": x, "y": y }));
            }
            let ref_id = parse_numeric_ref_id(args)?;
            let sel = args.get("selector").and_then(|v| v.as_str()).unwrap_or("").trim();
            let text = args
                .get("text")
                .or_else(|| args.get("element"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if ref_id.is_empty() && sel.is_empty() && text.is_empty() {
                return Err("ref, selector, text veya (x, y) gerekli".into());
            }
            let ref_js = serde_json::to_string(&ref_id).unwrap_or_else(|_| "\"\"".into());
            let sel_js = serde_json::to_string(sel).unwrap_or_else(|_| "\"\"".into());
            let txt_js = serde_json::to_string(text).unwrap_or_else(|_| "\"\"".into());
            let js = format!(
                r#"(() => {{
                    const refId = {ref_js};
                    const sel = {sel_js};
                    const txt = {txt_js}.toLowerCase();
                    const findRefDeep = (root, id) => {{
                      let hit = root.querySelector(`[data-jarvis-ref="${{id}}"]`);
                      if (hit) return hit;
                      for (const n of root.querySelectorAll('*')) {{
                        if (n.shadowRoot) {{ hit = findRefDeep(n.shadowRoot, id); if (hit) return hit; }}
                      }}
                      return null;
                    }};
                    let el = refId ? findRefDeep(document, refId) : null;
                    if (!el && sel) {{ try {{ el = document.querySelector(sel); }} catch {{}} }}
                    if (!el && txt) {{
                        const cand = Array.from(document.querySelectorAll('a, button, input[type="submit"], [role="button"], [role="link"]'));
                        el = cand.find(c => c.offsetParent !== null && (c.innerText || c.value || c.getAttribute('aria-label') || '').toLowerCase().includes(txt));
                    }}
                    if (!el) return {{ ok: false, error: 'Öğe bulunamadı (önce browser_snapshot ile ref alabilirsin)' }};
                    el.scrollIntoView({{ block: 'center' }});
                    el.click();
                    return {{ ok: true, ref: refId || undefined, tag: el.tagName, text: (el.innerText || el.value || '').trim().slice(0, 80) }};
                }})()"#
            );
            eval_js(&js)
        }
        "browser_type" | "type" | "fill" => {
            let text = args.get("text").and_then(|v| v.as_str()).unwrap_or("");
            let ref_id = parse_numeric_ref_id(args)?;
            let sel = args.get("selector").and_then(|v| v.as_str()).unwrap_or("").trim();
            let enter = args
                .get("submit")
                .or_else(|| args.get("enter"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            if !ref_id.is_empty() || !sel.is_empty() {
                let ref_js = serde_json::to_string(&ref_id).unwrap_or_else(|_| "\"\"".into());
                let sel_js = serde_json::to_string(sel).unwrap_or_else(|_| "\"\"".into());
                let focus_js = format!(
                    r#"(() => {{
                        const refId = {ref_js};
                        const sel = {sel_js};
                        const findRefDeep = (root, id) => {{
                      let hit = root.querySelector(`[data-jarvis-ref="${{id}}"]`);
                      if (hit) return hit;
                      for (const n of root.querySelectorAll('*')) {{
                        if (n.shadowRoot) {{ hit = findRefDeep(n.shadowRoot, id); if (hit) return hit; }}
                      }}
                      return null;
                    }};
                    let el = refId ? findRefDeep(document, refId) : null;
                        if (!el && sel) {{ try {{ el = document.querySelector(sel); }} catch {{}} }}
                        if (!el) return false;
                        el.scrollIntoView({{ block: 'center' }});
                        el.focus();
                        const proto = el.tagName === 'TEXTAREA' ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
                        const setter = Object.getOwnPropertyDescriptor(proto, 'value')?.set;
                        if (setter) setter.call(el, '');
                        else if ('value' in el) el.value = '';
                        el.dispatchEvent(new Event('input', {{ bubbles: true }}));
                        el.dispatchEvent(new Event('change', {{ bubbles: true }}));
                        return true;
                    }})()"#
                );
                if eval_js(&focus_js)?.as_bool() != Some(true) {
                    return Err("Hedef giriş öğesi bulunamadı (önce browser_snapshot ile ref alabilirsin)".into());
                }
            } else {
                let _ = eval_js(
                    r#"(() => {
                        if (document.activeElement && ['INPUT','TEXTAREA'].includes(document.activeElement.tagName)) return true;
                        const el = document.querySelector('input[type="search"], input[name="q"], input[type="text"], textarea');
                        if (el) { el.focus(); return true; }
                        return false;
                    })()"#,
                );
            }
            cdp_dispatch_action(ws_url, "type", &json!({ "text": text, "enter": enter }))
        }
        "browser_select" | "select" | "select_option" => {
            let ref_id = parse_numeric_ref_id(args)?;
            let sel = args.get("selector").and_then(|v| v.as_str()).unwrap_or("").trim();
            let val = args
                .get("value")
                .or_else(|| args.get("label"))
                .or_else(|| args.get("text"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if val.is_empty() {
                return Err("value veya label gerekli".into());
            }
            let ref_js = serde_json::to_string(&ref_id).unwrap_or_else(|_| "\"\"".into());
            let sel_js = serde_json::to_string(sel).unwrap_or_else(|_| "\"\"".into());
            let val_js = serde_json::to_string(val).unwrap_or_else(|_| "\"\"".into());
            let js = format!(
                r#"(() => {{
                    const refId = {ref_js};
                    const sel = {sel_js};
                    const target = {val_js}.toLowerCase();
                    const findRefDeep = (root, id) => {{
                      let hit = root.querySelector(`[data-jarvis-ref="${{id}}"]`);
                      if (hit) return hit;
                      for (const n of root.querySelectorAll('*')) {{
                        if (n.shadowRoot) {{ hit = findRefDeep(n.shadowRoot, id); if (hit) return hit; }}
                      }}
                      return null;
                    }};
                    let el = refId ? findRefDeep(document, refId) : null;
                    if (!el && sel) {{ try {{ el = document.querySelector(sel); }} catch {{}} }}
                    if (!el || el.tagName !== 'SELECT') return {{ ok: false, error: 'Select öğesi bulunamadı' }};
                    const opt = Array.from(el.options).find(o => o.value.toLowerCase() === target || (o.text || '').trim().toLowerCase().includes(target));
                    if (!opt) return {{ ok: false, error: 'Seçenek bulunamadı' }};
                    el.value = opt.value;
                    el.dispatchEvent(new Event('input', {{ bubbles: true }}));
                    el.dispatchEvent(new Event('change', {{ bubbles: true }}));
                    return {{ ok: true, value: opt.value, text: (opt.text || '').trim() }};
                }})()"#
            );
            eval_js(&js)
        }
        "browser_wait_for" | "wait_for" | "wait" => {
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
                    const wantTxt = {txt_js}.toLowerCase();
                    const wantSel = {sel_js};
                    const deadline = Date.now() + {timeout_ms};
                    while (Date.now() < deadline) {{
                        let selOk = !wantSel;
                        if (wantSel) {{ try {{ selOk = Boolean(document.querySelector(wantSel)); }} catch {{ return {{ ok: false, error: 'Geçersiz CSS seçicisi' }}; }} }}
                        const txtOk = !wantTxt || (document.body?.innerText || '').toLowerCase().includes(wantTxt);
                        if (selOk && txtOk) return {{ ok: true, url: location.href }};
                        await new Promise(r => setTimeout(r, 150));
                    }}
                    return {{ ok: false, timeout: true, url: location.href }};
                }})()"#
            );
            eval_js_timeout(&js, Duration::from_millis(timeout_ms.saturating_add(3000)))
        }
        "browser_console" | "console" | "console_messages" => {
            eval_js("(() => ({ items: (window.__jarvisConsoleLog || []).slice(-30) }))()")
        }
        "browser_network" | "network" | "network_requests" => {
            eval_js("(() => ({ items: (window.__jarvisNetLog || []).slice(-30) }))()")
        }
        "browser_screenshot" | "screenshot" => {
            let badges = args.get("badges").and_then(|v| v.as_bool()).unwrap_or(false);
            if badges {
                let _ = eval_js(
                    r#"(() => {
                        document.querySelectorAll('.__jarvis-som-badge').forEach(e => e.remove());
                        for (const el of document.querySelectorAll('[data-jarvis-ref]')) {
                            const r = el.getBoundingClientRect();
                            if (r.width < 2 || r.height < 2) continue;
                            const b = document.createElement('div');
                            b.className = '__jarvis-som-badge';
                            b.textContent = el.getAttribute('data-jarvis-ref');
                            b.style.cssText = `position:fixed;left:${Math.max(0,r.left)}px;top:${Math.max(0,r.top)}px;z-index:2147483647;background:#ef4444;color:#fff;font:700 11px/1 monospace;padding:2px 4px;border-radius:4px;pointer-events:none;box-shadow:0 1px 3px rgba(0,0,0,.6);`;
                            document.body.appendChild(b);
                        }
                        return true;
                    })()"#,
                );
            }
            let shot = cdp_ws_command(
                ws_url,
                "Page.captureScreenshot",
                json!({ "format": "jpeg", "quality": 65 }),
            );
            if badges {
                let _ = eval_js("document.querySelectorAll('.__jarvis-som-badge').forEach(e => e.remove())");
            }
            let res = shot?;
            let b64 = res
                .get("data")
                .or_else(|| res.pointer("/result/data"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if b64.is_empty() {
                return Err("Ekran görüntüsü alınamadı".into());
            }
            Ok(json!({
                "ok": true,
                "format": "jpeg",
                "base64_len": b64.len(),
                "data_url": format!("data:image/jpeg;base64,{b64}")
            }))
        }
        "browser_scroll" | "scroll" => {
            let dy = args.get("deltaY").or_else(|| args.get("y")).and_then(|v| v.as_f64()).unwrap_or(500.0);
            cdp_dispatch_action(ws_url, "scroll", &json!({ "deltaY": dy }))
        }
        "browser_back" | "back" => cdp_dispatch_action(ws_url, "back", &json!({})),
        "browser_forward" | "forward" => cdp_dispatch_action(ws_url, "forward", &json!({})),
        "browser_reload" | "reload" => cdp_dispatch_action(ws_url, "reload", &json!({})),
        "browser_eval" | "browser_evaluate" | "eval" => {
            let confirmed = args
                .get("confirm")
                .or_else(|| args.get("onay"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            if !confirmed {
                return Err(
                    "Güvenlik engeli: 'browser_eval' keyfi JavaScript çalıştırır. Yalnızca açık kullanıcı onayıyla 'confirm: true' parametresi verilerek kullanılabilir."
                        .into(),
                );
            }
            let code = args
                .get("code")
                .or_else(|| args.get("expression"))
                .or_else(|| args.get("function"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if code.trim().is_empty() {
                return Err("code/expression gerekli".into());
            }
            eval_js(code)
        }
        "browser_press_key" | "key" => {
            let key = args.get("key").and_then(|v| v.as_str()).unwrap_or("Enter");
            cdp_dispatch_action(ws_url, "key", &json!({ "key": key }))
        }
        other => Err(format!("Desteklenmeyen tarayıcı aracı: {other}. Kullanılabilir: browser_navigate, browser_snapshot, browser_click, browser_type, browser_select, browser_wait_for, browser_console, browser_network, browser_screenshot, browser_scroll, browser_back, browser_forward, browser_reload, browser_press_key, browser_eval")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_eval_requires_explicit_confirm_and_ref_rejects_css_injection() {
        let err = cdp_run_agent_tool(
            "ws://127.0.0.1:9222/devtools/page/1",
            "browser_eval",
            &json!({ "code": "document.cookie" }),
        )
        .unwrap_err();
        assert!(err.contains("confirm: true"), "err={err}");

        let ref_err = cdp_run_agent_tool(
            "ws://127.0.0.1:9222/devtools/page/1",
            "browser_click",
            &json!({ "ref": "1\"], a[href*=x" }),
        )
        .unwrap_err();
        assert!(ref_err.contains("Geçersiz ref"), "ref_err={ref_err}");
        assert_eq!(parse_numeric_ref_id(&json!({ "ref": "e42" })).unwrap(), "42");
        assert_eq!(parse_numeric_ref_id(&json!({ "ref": 7 })).unwrap(), "7");
    }
}


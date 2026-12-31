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
            crate::is_safe_browser_navigation_url(&url)?;
            crate::WebAccessPolicy::for_public_web().check_url(&url)?;
            let nav_res = cdp_dispatch_action(ws_url, "navigate", &json!({ "url": url }))?;
            let _ = eval_js("window.__minusWaitIdle ? window.__minusWaitIdle(240, 2000) : true");
            if let Ok(Value::String(final_url)) = eval_js("location.href")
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
        "browser_snapshot" | "snapshot" | "read" => {
            let js = r#"(async () => {
                if (window.__minusWaitIdle) { try { await window.__minusWaitIdle(180, 1400); } catch {} }
                const text = (document.body?.innerText || '').replace(/\s+\n/g, '\n').trim().slice(0, 5500);
                const selection = (window.getSelection?.()?.toString() || '').trim().slice(0, 1800);
                const q = 'a[href], button, input:not([type="hidden"]), textarea, select, [contenteditable="true"], [role="button"], [role="link"]';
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
                  el.setAttribute('data-jarvis-ref', String(refId));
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
                const consoleErrs = (window.__jarvisConsoleLog || []).filter(x => x.level !== 'warn').slice(-12);
                const netErrs = (window.__jarvisNetLog || []).slice(-12);
                return { url: location.href, title: document.title, text, selection, console_errors: consoleErrs, net_errors: netErrs, elements };
            })()"#;
            let raw_snap = eval_js(js)?;
            Ok(crate::redact_json_value(&raw_snap))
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
                    const txt = {txt_js}.toLocaleLowerCase('tr-TR');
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
                        el = cand.find(c => c.offsetParent !== null && (c.innerText || c.value || c.getAttribute('aria-label') || '').toLocaleLowerCase('tr-TR').includes(txt));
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
                let text_js = serde_json::to_string(text).unwrap_or_else(|_| "\"\"".into());
                let focus_js = format!(
                    r#"(() => {{
                        const refId = {ref_js};
                        const sel = {sel_js};
                        const valText = {text_js};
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
                        if (!el) return 'missing';
                        el.scrollIntoView({{ block: 'center' }});
                        el.focus();
                        if (el.tagName === 'SELECT') {{
                          const opt = Array.from(el.options || []).find(o => o.value === valText || o.text === valText);
                          if (!opt) return 'missing';
                          el.value = opt.value;
                          el.dispatchEvent(new Event('input', {{ bubbles: true }}));
                          el.dispatchEvent(new Event('change', {{ bubbles: true }}));
                          return 'selected';
                        }}
                        if (el.isContentEditable) {{
                          el.innerText = '';
                          el.dispatchEvent(new Event('input', {{ bubbles: true }}));
                          return 'ready';
                        }}
                        const proto = el.tagName === 'TEXTAREA' ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
                        const setter = Object.getOwnPropertyDescriptor(proto, 'value')?.set;
                        if (setter) setter.call(el, '');
                        else if ('value' in el) el.value = '';
                        el.dispatchEvent(new Event('input', {{ bubbles: true }}));
                        el.dispatchEvent(new Event('change', {{ bubbles: true }}));
                        return 'ready';
                    }})()"#
                );
                match eval_js(&focus_js)?.as_str() {
                    Some("selected") => return Ok(json!({ "ok": true, "selected": text })),
                    Some("ready") => {}
                    _ => {
                        return Err("Hedef giriş öğesi bulunamadı (önce browser_snapshot ile ref alabilirsin)".into());
                    }
                }
            } else {
                let _ = eval_js(
                    r#"(() => {
                        if (document.activeElement && (['INPUT','TEXTAREA','SELECT'].includes(document.activeElement.tagName) || document.activeElement.isContentEditable)) return true;
                        const el = document.querySelector('input[type="search"], input[name="q"], input[type="text"], textarea, [contenteditable="true"]');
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
                    const target = {val_js}.toLocaleLowerCase('tr-TR');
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
                    const opt = Array.from(el.options).find(o => o.value.toLocaleLowerCase('tr-TR') === target || (o.text || '').trim().toLocaleLowerCase('tr-TR').includes(target));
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
            eval_js_timeout(&js, Duration::from_millis(timeout_ms.saturating_add(3000)))
        }
        "browser_console" | "console" | "console_messages" => {
            let raw = eval_js("(() => ({ items: (window.__jarvisConsoleLog || []).slice(-30) }))()")?;
            Ok(redact_and_cap_tool_json(&raw, MAX_AGENT_TOOL_JSON_BYTES))
        }
        "browser_network" | "network" | "network_requests" => {
            let raw = eval_js("(() => ({ items: (window.__jarvisNetLog || []).slice(-30) }))()")?;
            Ok(redact_and_cap_tool_json(&raw, MAX_AGENT_TOOL_JSON_BYTES))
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
                .or_else(|| args.get("confirmed"))
                .or_else(|| args.get("onay"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            if !confirmed {
                return Err(
                    "Güvenlik engeli: 'browser_eval' keyfi JavaScript çalıştırır. Yalnızca açık kullanıcı onayıyla 'confirm: true' parametresi verilerek kullanılabilir."
                        .into(),
                );
            }
            let server_allowed = std::env::var("MINUS_ALLOW_BROWSER_EVAL")
                .map(|v| v.trim() == "1" || v.eq_ignore_ascii_case("true"))
                .unwrap_or(false);
            if !server_allowed {
                return Err(
                    "Güvenlik engeli: 'browser_eval' sunucu politikası tarafından devre dışı (istemci 'confirm'/'confirmed' argümanı sunucu onayını atlayamaz)."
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
            // İzole dünya (Page.createIsolatedWorld) üzerinden değerlendir
            let eval_params = if let Ok(ft) = cdp_ws_command_with_timeout(
                ws_url,
                "Page.getFrameTree",
                json!({}),
                Duration::from_secs(4),
            ) && let Some(fid) = ft.pointer("/frameTree/frame/id").and_then(|v| v.as_str())
                && let Ok(iw) = cdp_ws_command_with_timeout(
                    ws_url,
                    "Page.createIsolatedWorld",
                    json!({ "frameId": fid, "worldName": "minus_isolated" }),
                    Duration::from_secs(4),
                )
                && let Some(ctx_id) = iw.get("executionContextId").and_then(|v| v.as_i64())
            {
                json!({ "expression": code, "returnByValue": true, "awaitPromise": true, "contextId": ctx_id })
            } else {
                json!({ "expression": code, "returnByValue": true, "awaitPromise": true })
            };
            let res = cdp_ws_command_with_timeout(
                ws_url,
                "Runtime.evaluate",
                eval_params,
                Duration::from_secs(12),
            )?;
            if let Some(exc) = res.pointer("/exceptionDetails/text").and_then(|v| v.as_str()) {
                return Err(format!("JS hatası: {exc}"));
            }
            let val = res.pointer("/result/value").cloned().unwrap_or(json!(null));
            Ok(redact_and_cap_tool_json(&val, MAX_AGENT_TOOL_JSON_BYTES))
        }
        "browser_press_key" | "key" => {
            let key = args.get("key").and_then(|v| v.as_str()).unwrap_or("Enter");
            cdp_dispatch_action(ws_url, "key", &json!({ "key": key }))
        }
        other => Err(format!("Desteklenmeyen tarayıcı aracı: {other}. Kullanılabilir: browser_navigate, browser_snapshot, browser_click, browser_type, browser_select, browser_wait_for, browser_console, browser_network, browser_screenshot, browser_scroll, browser_back, browser_forward, browser_reload, browser_press_key, browser_eval")),
    }
}

const MAX_AGENT_TOOL_JSON_BYTES: usize = 64 * 1024;

pub(crate) fn redact_and_cap_tool_json(v: &Value, max_bytes: usize) -> Value {
    let redacted = crate::redact_json_value(v);
    let serialized = serde_json::to_string(&redacted).unwrap_or_default();
    if serialized.len() <= max_bytes {
        return redacted;
    }
    let preview: String = serialized.chars().take(max_bytes.min(4096)).collect();
    json!({
        "truncated": true,
        "original_bytes": serialized.len(),
        "max_bytes": max_bytes,
        "preview": preview
    })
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

        // Destructive: confirm/confirmed argümanı sunucu politikasını atlayamamalı
        let bypass_err = cdp_run_agent_tool(
            "ws://127.0.0.1:9222/devtools/page/1",
            "browser_eval",
            &json!({ "confirm": true, "confirmed": true, "code": "1+1" }),
        )
        .unwrap_err();
        assert!(bypass_err.contains("sunucu politikası"), "bypass_err={bypass_err}");
    }

    #[test]
    fn p16_redact_and_cap_tool_json_redacts_secrets_and_caps_oversized_payload() {
        let sk_dummy = concat!("sk-", "browserLeak999");
        let frag_url = format!("{}://docs.rs/cb#access_token=fragSecret77", "https");
        let input = json!({
            "logs": [
                format!("token={sk_dummy}"),
                "ŞİFRE=cokGizli123",
                "normal satır"
            ],
            "url": frag_url
        });
        let small = redact_and_cap_tool_json(&input, MAX_AGENT_TOOL_JSON_BYTES);
        let small_s = serde_json::to_string(&small).unwrap();
        assert!(!small_s.contains(sk_dummy), "secret sızmamalı: {small_s}");
        assert!(!small_s.contains("cokGizli123"), "Türkçe şifre sızmamalı: {small_s}");
        assert!(!small_s.contains("fragSecret77"), "fragment token sızmamalı: {small_s}");
        assert!(small_s.contains("normal satır"));

        // Yıkıcı: 64 KiB üstü yük kırpılmalı ve meta alanları dönmeli
        let huge = json!({ "blob": "A".repeat(MAX_AGENT_TOOL_JSON_BYTES + 2048) });
        let capped = redact_and_cap_tool_json(&huge, MAX_AGENT_TOOL_JSON_BYTES);
        assert_eq!(capped["truncated"], json!(true));
        assert!(capped["original_bytes"].as_u64().unwrap() > MAX_AGENT_TOOL_JSON_BYTES as u64);
        assert_eq!(capped["max_bytes"], json!(MAX_AGENT_TOOL_JSON_BYTES));
        assert!(capped["preview"].as_str().unwrap().len() <= 4096);
    }
}


//! Tıklama, yazma, seçme ve tuş eylemleri.

use super::*;

pub(super) fn browser_click_tool(ws_url: &str, args: &Value) -> Result<Value, String> {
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
              let hit = root.querySelector(`[data-minus-ref="${{id}}"]`);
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
    eval_js(ws_url, &js)
}

pub(super) fn browser_type_tool(ws_url: &str, args: &Value) -> Result<Value, String> {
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
              let hit = root.querySelector(`[data-minus-ref="${{id}}"]`);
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
        match eval_js(ws_url, &focus_js)?.as_str() {
            Some("selected") => return Ok(json!({ "ok": true, "selected": text })),
            Some("ready") => {}
            _ => {
                return Err("Hedef giriş öğesi bulunamadı (önce browser_snapshot ile ref alabilirsin)".into());
            }
        }
    } else {
        let _ = eval_js(ws_url, 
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

pub(super) fn browser_select_tool(ws_url: &str, args: &Value) -> Result<Value, String> {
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
              let hit = root.querySelector(`[data-minus-ref="${{id}}"]`);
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
    eval_js(ws_url, &js)
}

pub(super) fn browser_press_key_tool(ws_url: &str, args: &Value) -> Result<Value, String> {
    let key = args.get("key").and_then(|v| v.as_str()).unwrap_or("Enter");
    cdp_dispatch_action(ws_url, "key", &json!({ "key": key }))
}

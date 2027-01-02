//! Ekran görüntüsü ve betik çalıştırma eylemleri.

use super::*;

pub(super) fn browser_screenshot_tool(ws_url: &str, args: &Value) -> Result<Value, String> {
    let badges = args.get("badges").and_then(|v| v.as_bool()).unwrap_or(false);
    if badges {
        let _ = eval_js(ws_url, 
            r#"(() => {
                document.querySelectorAll('.__minus-som-badge').forEach(e => e.remove());
                for (const el of document.querySelectorAll('[data-minus-ref]')) {
                    const r = el.getBoundingClientRect();
                    if (r.width < 2 || r.height < 2) continue;
                    const b = document.createElement('div');
                    b.className = '__minus-som-badge';
                    b.textContent = el.getAttribute('data-minus-ref');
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
        let _ = eval_js(ws_url, "document.querySelectorAll('.__minus-som-badge').forEach(e => e.remove())");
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

pub(super) fn browser_eval_tool(ws_url: &str, args: &Value) -> Result<Value, String> {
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

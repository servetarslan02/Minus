//! Sculta aracı çağrısı ve ürettiği dosyalar.

use super::*;

/// Sculta'nın yazacağı dosyalar (`out`, `path`, `paths`) yalnızca adla verildiyse sohbetin klasörüne konur; yoksa
/// Minus'un kendi klasörüne düşer ve model onları arar. Sonuçta tam yol görünür.
pub(super) fn sculta_files_in_chat(state: &AppState, sid: Option<&str>, mut args: Value) -> Value {
    let fix = |v: &mut Value| {
        let Some(path) = v.as_str().map(str::trim).filter(|p| !p.is_empty()).map(|p| resolve_fs_tool_path(state, sid, p, true)) else { return };
        if let Some(dir) = path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        *v = json!(path.display().to_string());
    };
    for key in ["out", "path", "paths"] {
        match args.get_mut(key) {
            Some(Value::Array(items)) => items.iter_mut().for_each(fix),
            Some(one) => fix(one),
            None => {}
        }
    }
    args
}

/// Sculta çağrısının aracı ve değerleri. Model sarmalayıcının adını araç sanıp asıl çağrıyı bir kat içe
/// koyabiliyor ya da aracı yazmadan yalnız kod verebiliyor.
pub(super) fn sculta_call(args: &Value) -> (String, Value) {
    let mut call = args;
    let named = |v: &Value| v.get("tool").and_then(Value::as_str).unwrap_or("").trim().to_string();
    while named(call) == "call_sculta" && call.get("args").is_some_and(Value::is_object) {
        call = &call["args"];
    }
    let mut tool = named(call);
    let mut values = call.get("args").cloned().unwrap_or_else(|| {
        let mut rest = call.as_object().cloned().unwrap_or_default();
        rest.retain(|k, _| !matches!(k.as_str(), "tool" | "server") && !k.starts_with('_'));
        Value::Object(rest)
    });
    if matches!(tool.as_str(), "" | "call_sculta") && values.get("code").is_some() {
        tool = "eval".into();
    }
    if let Some(map) = values.as_object_mut() {
        map.remove("tool");
    }
    (tool, values)
}

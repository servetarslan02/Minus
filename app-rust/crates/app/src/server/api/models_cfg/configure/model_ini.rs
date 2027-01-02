//! modeller.ini girdisinin yazılması.

use super::*;

/// Yerel modelin girdisini `modeller.ini` içine yazar.
pub(super) fn write_model_ini(state: &Arc<AppState>, id: &str, path: &str, mmproj: &str, ini_keys: &[&str], get_str_field: &dyn Fn(&str) -> Option<String>) -> Result<(), Response> {
    let id_low = id.to_ascii_lowercase();
    if id.contains('\r')
        || id.contains('\n')
        || id.contains('\0')
        || id.contains('[')
        || id.contains(']')
        || id.contains('=')
        || id.contains('/')
        || id.contains('\\')
        || matches!(id_low.as_str(), "*" | "global")
    {
        return Err(crate::server::api_error(StatusCode::BAD_REQUEST, "Geçersiz veya ayrılmış model kimliği"));
    }
    let ini_raw = match read_ini(&state.paths.modeller_ini) {
        Ok(raw) => raw,
        Err(e) => return Err(crate::server::api_error(StatusCode::INTERNAL_SERVER_ERROR, e)),
    };
    let mut sections = parse_ini_sections(&ini_raw);
    let entry = sections.entry(id.to_string()).or_default();
    if !path.is_empty() {
        entry.insert("model".to_string(), path.to_string());
    }
    if !mmproj.is_empty() {
        entry.insert("mmproj".to_string(), mmproj.to_string());
    }
    for k in ini_keys {
        if let Some(s) = get_str_field(k)
            && !s.is_empty() {
                if s.contains('\r') || s.contains('\n') || s.contains('\0') {
                    return Err(crate::server::api_error(StatusCode::BAD_REQUEST, format!("Geçersiz {k} değeri: satır sonu veya NUL içeremez")));
                }
                entry.insert(k.to_string(), s);
            }
    }
    if let Err(e) = replace_ini(&state.paths.modeller_ini, merge_ini_sections(&ini_raw, &sections).as_bytes()) {
        return Err(crate::server::api_error(StatusCode::INTERNAL_SERVER_ERROR, format!("modeller.ini yazılamadı: {e}")));
    }
    Ok(())
}

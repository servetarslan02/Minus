//! Profil argüman listesini okur ve yazar.

use super::*;

pub(super) fn get_arg_val(args: &[Value], flag: &str) -> Option<String> {
    for i in 0..args.len().saturating_sub(1) {
        if args[i].as_str() == Some(flag)
            && let Some(v) = args[i + 1].as_str() {
                return Some(v.to_string());
            }
    }
    None
}

pub(super) fn has_arg_flag(args: &[Value], flag: &str) -> bool {
    args.iter().any(|a| a.as_str() == Some(flag))
}

pub(super) fn set_arg_val(args: &mut Vec<Value>, flag: &str, value: &str) {
    for i in 0..args.len().saturating_sub(1) {
        if args[i].as_str() == Some(flag) {
            args[i + 1] = json!(value);
            return;
        }
    }
    args.push(json!(flag));
    args.push(json!(value));
}

pub(super) fn set_arg_bool_flag(args: &mut Vec<Value>, flag: &str, enabled: bool) {
    let present = has_arg_flag(args, flag);
    if enabled && !present {
        args.push(json!(flag));
    } else if !enabled && present {
        args.retain(|v| v.as_str() != Some(flag));
    }
}

pub(super) fn remove_arg_val(args: &mut Vec<Value>, flag: &str) {
    while let Some(pos) = args.iter().position(|v| v.as_str() == Some(flag)) {
        args.remove(pos);
        if pos < args.len() && !args[pos].as_str().unwrap_or("").starts_with("--") {
            args.remove(pos);
        }
    }
}

pub(super) fn sanitize_profile_path_input(val: &str) -> Result<String, String> {
    let trimmed = val.trim();
    if trimmed.chars().any(|c| c == '\0' || c == '\n' || c == '\r') {
        return Err("Dosya yolu geçersiz kontrol karakteri içeriyor.".to_string());
    }
    Ok(trimmed.to_string())
}

pub(crate) fn strip_utf8_bom(s: &str) -> &str {
    s.strip_prefix('\u{FEFF}').unwrap_or(s)
}

pub(super) fn remove_arg_with_val(arr: &mut Vec<Value>, flag: &str) {
    remove_arg_val(arr, flag);
}

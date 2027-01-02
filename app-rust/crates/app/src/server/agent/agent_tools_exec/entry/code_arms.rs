//! Proje ve kod inceleme araçları.

use super::*;

/// Projenin yapısını özetler.
pub(super) fn analyze_project(state: &AppState, sid: Option<&str>, args: &Value) -> String {
    let target = args
        .get("path")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            let p = std::path::PathBuf::from(s);
            if p.is_absolute() { p } else { session_workspace(state, sid).join(p) }
        })
        .unwrap_or_else(|| session_workspace(state, sid));
    if is_protected_windows_path(&target) {
        return "Güvenlik engeli: Korumalı sistem veya sır dizini analiz edilemez.".to_string();
    }
    short_results::project(&minus_tools::project_intel::analyze_project(&target))
}

/// Söz dizimine göre kod araması.
pub(super) fn ast_search(state: &AppState, sid: Option<&str>, args: &Value) -> String {
    let pat = args.get("pattern").and_then(|v| v.as_str()).unwrap_or("");
    let lang = args.get("lang").and_then(|v| v.as_str()).unwrap_or("");
    let target = args
        .get("path")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            let p = std::path::PathBuf::from(s);
            if p.is_absolute() { p } else { session_workspace(state, sid).join(p) }
        });
    if let Some(ref t) = target
        && is_protected_windows_path(t)
    {
        return "Güvenlik engeli: Korumalı sistem veya sır yolunda AST araması yapılamaz.".to_string();
    }
    let lim = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(25) as usize;
    let target = target.unwrap_or_else(|| session_workspace(state, sid));
    match minus_tools::project_intel::run_ast_grep(&state.paths.root, pat, lang, &target, lim, &is_protected_windows_path) {
        Ok(v) => short_results::code_matches(&v),
        Err(e) => format!("Error: ast_search: {e}"),
    }
}

/// Dosya ana hattı, tanım ve kullanım araması.
pub(super) fn symbol_query(state: &AppState, sid: Option<&str>, name: &str, args: &Value) -> String {
    use minus_tools::symbols;
    let arg = |key: &str| args.get(key).and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty());
    let number = |key: &str| args.get(key).and_then(|v| v.as_u64()).and_then(|n| usize::try_from(n).ok());
    let needs = if name == "file_outline" { "path" } else { "name" };
    let Some(asked) = arg(needs) else { return format!("Error: {name} requires '{needs}'.") };
    let workspace = session_workspace(state, sid);
    let target = arg("path").map_or_else(|| workspace.clone(), |p| workspace.join(p));
    let blocked = |p: &Path| is_protected_windows_path(p) || is_sensitive_filename(p);
    if blocked(&target) || has_symlink_component(&target, Some(&workspace)) {
        return "Güvenlik engeli: Korumalı ya da gizli dosyada kod araması yapılamaz.".to_string();
    }
    let limit = number("limit").unwrap_or(50);
    let closest = |none: bool| if none { symbols::suggest_symbols(&target, asked, 3, &blocked) } else { Vec::new() };
    let result = match name {
        "file_outline" => symbols::outline(&target).map(|syms| short_results::symbol_outline(&workspace, &target, &syms, number("skip").unwrap_or(0))),
        "find_symbol" => symbols::find_symbol(&target, asked, &blocked).map(|f| short_results::symbol_matches(&workspace, asked, &f, limit, &closest(f.items.is_empty()))),
        _ => symbols::find_references(&target, asked, &blocked).map(|f| short_results::symbol_references(&workspace, asked, &f, limit, &closest(f.items.is_empty()))),
    };
    result.unwrap_or_else(|e| format!("Error: {name}: {e}"))
}

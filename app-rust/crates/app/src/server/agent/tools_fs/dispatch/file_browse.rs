//! Dosya bulma ve klasör listeleme araçları.

use super::*;

pub(super) fn find_files_tool(state: &AppState, sid: Option<&str>, _name: &str, args: &Value) -> Option<String> {
    Some({
        let pattern = args
            .get("pattern")
            .or_else(|| args.get("query"))
            .or_else(|| args.get("name"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        if pattern.is_empty() {
            return Some("Hata: pattern boş (ör. \"*.rs\", \"src/**/*.tsx\", \"config\").".to_string());
        }
        let base = match search_base(state, sid, args) {
            Ok(p) => p,
            Err(e) => return Some(e),
        };
        if !base.is_dir() {
            return Some(format!("Hata: Klasör bulunamadı: {}", shown(&base)));
        }
        let max = args.get("max_results").and_then(|v| v.as_u64()).unwrap_or(100).clamp(1, 1000) as usize;
        match minus_tools::search::find_files(&base, &session_workspace(state, sid), pattern, max, protected_path_filter()) {
            Ok(t) => t,
            Err(e) => format!("Hata: {e}"),
        }
    })
}

pub(super) fn list_directory_tool(state: &AppState, sid: Option<&str>, args: &Value) -> Option<String> {
    Some({
        let p_str = args.get("path").and_then(|v| v.as_str()).unwrap_or(".").trim();
        let raw_candidate = resolve_fs_tool_path(state, sid, p_str, false);
        if let Ok(sym_meta) = fs::symlink_metadata(&raw_candidate)
            && sym_meta.file_type().is_symlink()
        {
            return Some("Güvenlik engeli: Sembolik bağ (symlink) okunamaz.".to_string());
        }
        let abs = match resolve_and_confine_fs_path(state, sid, p_str, false) {
            Ok(p) => p,
            Err(e) => return Some(e),
        };
        if let Ok(sym_meta) = fs::symlink_metadata(&abs)
            && sym_meta.file_type().is_symlink()
        {
            return Some("Güvenlik engeli: Sembolik bağ (symlink) okunamaz.".to_string());
        }
        const MAX_LIST_ENTRIES: usize = 250;
        let max_entries = args
            .get("max_results")
            .and_then(|v| v.as_u64())
            .map(|n| (n as usize).clamp(1, 2_000))
            .unwrap_or(MAX_LIST_ENTRIES);
        match fs::read_dir(&abs) {
            Ok(entries) => {
                let mut rows = Vec::new();
                for e in entries.flatten() {
                    let ep = e.path();
                    let kind = e.file_type();
                    let linked = kind.as_ref().map_or(true, |t| t.is_symlink());
                    if if linked { is_protected_windows_path(&ep) } else { is_protected_entry(&ep) } {
                        continue;
                    }
                    let (ft, sz) = match kind {
                        Ok(t) if t.is_symlink() => ("symlink", 0u64),
                        Ok(t) if t.is_dir() => ("dir", 0u64),
                        _ => ("file", e.metadata().map(|m| m.len()).unwrap_or(0)),
                    };
                    rows.push(format!("{ft}\t{}\t{sz}", e.file_name().to_string_lossy()));
                }
                rows.sort();
                let total_seen = rows.len();
                rows.truncate(max_entries);
                if rows.is_empty() {
                    "(boş klasör)".to_string()
                } else if total_seen > rows.len() {
                    format!(
                        "{}\n[KESİLDİ: {} öğeden ilk {} tanesi gösterildi, {} öğe daha var. Ada göre bulmak için find_files kullan.]",
                        rows.join("\n"),
                        total_seen,
                        rows.len(),
                        total_seen - rows.len()
                    )
                } else {
                    rows.join("\n")
                }
            }
            Err(e) => format!("Dizin okuma hatası ({}): {e}", shown(&abs)),
        }
    })
}

pub(super) fn directory_tree_tool(state: &AppState, sid: Option<&str>, args: &Value) -> Option<String> {
    Some({
        let p_str = args.get("path").and_then(|v| v.as_str()).unwrap_or(".").trim();
        let max_depth = args
            .get("max_depth")
            .and_then(|v| v.as_u64())
            .map(|d| d as usize);
        let raw_candidate = resolve_fs_tool_path(state, sid, p_str, false);
        if let Ok(sym_meta) = fs::symlink_metadata(&raw_candidate)
            && sym_meta.file_type().is_symlink()
        {
            return Some("Güvenlik engeli: Sembolik bağ (symlink) okunamaz.".to_string());
        }
        let abs = match resolve_and_confine_fs_path(state, sid, p_str, false) {
            Ok(p) => p,
            Err(e) => return Some(e),
        };
        if let Ok(sym_meta) = fs::symlink_metadata(&abs)
            && sym_meta.file_type().is_symlink()
        {
            return Some("Güvenlik engeli: Sembolik bağ (symlink) okunamaz.".to_string());
        }
        if !abs.is_dir() {
            format!("Hata: Klasör bulunamadı: {}. find_files ile ara.", shown(&abs))
        } else {
            directory_tree(&abs, max_depth)
        }
    })
}

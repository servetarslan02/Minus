use super::*;

pub(crate) fn is_protected_windows_path(path: &Path) -> bool {
    use std::path::Component;
    let raw = path.to_string_lossy().replace('/', "\\");
    // Aygıt yolları (`\\.\`), UNC ağ yolları (`\\server\...`) ve sürücü-göreli yollar (`C:foo`) engellenir.
    if raw.starts_with("\\\\.\\") || (raw.starts_with("\\\\") && !raw.starts_with("\\\\?\\")) {
        return true;
    }
    let raw_no_verbatim = raw.strip_prefix("\\\\?\\").unwrap_or(&raw);
    let raw_no_verbatim_low = raw_no_verbatim.to_ascii_lowercase();
    if raw_no_verbatim_low.starts_with("globalroot\\") || raw_no_verbatim_low.starts_with("unc\\") {
        return true;
    }
    // Sürücü harfi dışındaki `:` (NTFS Alternate Data Streams: `file.txt:stream`) engellenir.
    let colon_check = if raw_no_verbatim.len() >= 2 && raw_no_verbatim.as_bytes()[1] == b':' {
        // Sürücü-göreli yol (`C:foo`, üçüncü karakter `\` değil)
        if raw_no_verbatim.len() > 2 && raw_no_verbatim.as_bytes()[2] != b'\\' {
            return true;
        }
        &raw_no_verbatim[2..]
    } else {
        raw_no_verbatim
    };
    if colon_check.contains(':') {
        return true;
    }

    // Symlink / NTFS directory junction kaçışını yakalamak için mevcut en derin atayı kanonikleştir.
    let mut check_path = path.to_path_buf();
    let mut probe = path;
    while !probe.exists() {
        match probe.parent() {
            Some(p) if p != probe => probe = p,
            _ => break,
        }
    }
    if probe.exists()
        && let Ok(canon_ancestor) = fs::canonicalize(probe)
            && let Ok(rel_tail) = path.strip_prefix(probe) {
                check_path = canon_ancestor.join(rel_tail);
            }

    let mut norm = PathBuf::new();
    for comp in check_path.components() {
        match comp {
            Component::Prefix(p) => norm.push(p.as_os_str()),
            Component::RootDir => norm.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                norm.pop();
            }
            Component::Normal(c) => norm.push(c),
        }
    }
    let s = norm.to_string_lossy().to_ascii_lowercase().replace('/', "\\");
    let stripped = s.strip_prefix("\\\\?\\").unwrap_or(&s);
    if stripped == "c:\\windows" || stripped.starts_with("c:\\windows\\") {
        return true;
    }
    const PROTECTED_SUBPATHS: &[&str] = &[
        "\\.ssh\\",
        "\\.aws\\",
        "\\.gnupg\\",
        "\\.kube\\",
        "\\.docker\\config.json",
        "\\appdata\\local\\google\\chrome\\user data\\",
        "\\appdata\\local\\microsoft\\edge\\user data\\",
    ];
    if PROTECTED_SUBPATHS.iter().any(|sub| stripped.contains(sub))
        || stripped.ends_with("\\.ssh")
        || stripped.ends_with("\\.aws")
        || stripped.ends_with("\\.gnupg")
        || stripped.ends_with("\\.kube")
    {
        return true;
    }
    if let Ok(sys_root) = std::env::var("SystemRoot") {
        let sr = sys_root.trim().to_ascii_lowercase().replace('/', "\\");
        let sr = sr.trim_end_matches('\\');
        if !sr.is_empty() && (stripped == sr || stripped.starts_with(&format!("{sr}\\"))) {
            return true;
        }
    }
    // Minus kimlik doğrulama ve bulut API anahtarı dosyalarını ajan/medya erişiminden koru
    // (Win32 sonda nokta/boşluk normalizasyonu bypass'ına karşı trim_end_matches uygulanır)
    let file_name = norm
        .file_name()
        .and_then(|n| n.to_str())
        .map(|n| n.trim_end_matches(['.', ' ']).to_ascii_lowercase())
        .unwrap_or_default();
    matches!(
        file_name.as_str(),
        "auth.json" | "cloud-providers.json" | "embed-config.json"
    ) && stripped.contains("\\data\\")
}

pub(super) fn sandbox_category_for_file(filename: &str) -> &'static str {
    let ext = Path::new(filename)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "py" | "js" | "jsx" | "ts" | "tsx" | "rs" | "ps1" | "sh" | "cs" | "cpp" | "c" | "h" | "go" | "java" => "kodlar",
        "png" | "jpg" | "jpeg" | "webp" | "svg" | "gif" | "glb" | "gltf" | "fbx" | "obj" | "stl" | "mp4" | "webm" | "wav" | "mp3" | "ogg" => "medya",
        "csv" | "json" | "tsv" | "xlsx" | "xml" | "yaml" | "yml" => "veriler",
        _ => "belgeler",
    }
}

fn atomic_write_text(path: &Path, content: &str) -> std::io::Result<()> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static WRITE_SEQ: AtomicU64 = AtomicU64::new(0);
    let seq = WRITE_SEQ.fetch_add(1, Ordering::Relaxed);
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file");
    let tmp_path = path.with_file_name(format!(".{file_name}.tmp.{}.{seq}", std::process::id()));
    fs::write(&tmp_path, content)?;
    if let Err(err) = fs::rename(&tmp_path, path) {
        #[cfg(windows)]
        {
            if path.exists() && fs::remove_file(path).is_ok() && fs::rename(&tmp_path, path).is_ok() {
                return Ok(());
            }
        }
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    Ok(())
}

fn resolve_fs_tool_path(state: &AppState, sid: Option<&str>, p_str: &str, is_write: bool) -> PathBuf {
    let target = std::path::PathBuf::from(p_str);
    if target.is_absolute() {
        return target;
    }
    let has_dir_sep = p_str.contains('/') || p_str.contains('\\');
    if !has_dir_sep
        && let Some(sb_dir) = sid.and_then(|s| session_sandbox_dir(&state.paths.root, s)) {
            let cat = sandbox_category_for_file(p_str);
            let sb_path = sb_dir.join(cat).join(p_str);
            if is_write || sb_path.exists() {
                return sb_path;
            }
        }
    state.paths.root.join(target)
}

pub(super) fn try_exec_fs_tool(state: &AppState, name: &str, args: &Value) -> Option<String> {
    try_exec_fs_tool_with_sid(state, None, name, args)
}

pub(super) fn try_exec_fs_tool_with_sid(
    state: &AppState,
    sid: Option<&str>,
    name: &str,
    args: &Value,
) -> Option<String> {
    let out = match name {
        "dosya_oku" | "read_file" => {
            let p_str = args.get("path").and_then(|v| v.as_str()).unwrap_or("").trim();
            if p_str.is_empty() {
                return Some("Hata: path boş".to_string());
            }
            let abs = resolve_fs_tool_path(state, sid, p_str, false);
            if is_protected_windows_path(&abs) {
                return Some("Güvenlik engeli: Korumalı sistem veya sır dosyasından okuma yapılamaz.".to_string());
            }
            let ext_lower = abs
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            if matches!(ext_lower.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp") {
                return Some(match fs::metadata(&abs) {
                    Ok(meta) => {
                        let ps = abs.display().to_string();
                        format!(
                            "Görsel dosyası yüklendi ({} bayt): {ps}\n\n![Görsel]({ps})",
                            meta.len()
                        )
                    }
                    Err(e) => format!("Görsel okuma hatası ({}): {e}", abs.display()),
                });
            }
            const MAX_FS_READ_BYTES: u64 = 16 * 1024 * 1024;
            if let Ok(meta) = fs::metadata(&abs)
                && meta.len() > MAX_FS_READ_BYTES {
                    return Some(format!(
                        "Hata: Dosya çok büyük ({:.1} MB > 16 MB sınırı): {}. Belirli bir bölüm için `search_files` veya `powershell` (Get-Content -TotalCount) kullanın.",
                        (meta.len() as f64) / (1024.0 * 1024.0),
                        abs.display()
                    ));
                }
            match fs::read_to_string(&abs) {
                Ok(txt) => {
                    const MAX_READ_CHARS: usize = 64_000;
                    let start_opt = args.get("start_line").and_then(|v| v.as_u64()).map(|n| n as usize);
                    let end_opt = args.get("end_line").and_then(|v| v.as_u64()).map(|n| n as usize);
                    let total_lines = txt.lines().count();
                    let total_chars = txt.chars().count();
                    if start_opt.is_some() || end_opt.is_some() {
                        let lines: Vec<&str> = txt.lines().collect();
                        if total_lines == 0 {
                            return Some("[Satır 0..0 / Toplam 0]\n(boş dosya)".to_string());
                        }
                        let s = start_opt.unwrap_or(1).max(1).min(total_lines);
                        let e = end_opt.unwrap_or(total_lines).max(s).min(total_lines);
                        let mut out = format!("[Satır {s}..{e} / Toplam {total_lines}]\n");
                        for (offset, line) in lines[(s - 1)..e].iter().enumerate() {
                            out.push_str(&format!("{}: {}\n", s + offset, line));
                        }
                        if out.chars().count() > MAX_READ_CHARS {
                            let head = truncate_utf8_chars(&out, MAX_READ_CHARS);
                            let shown_lines = head.lines().count().saturating_sub(1);
                            format!(
                                "{head}\n\n[KESİLDİ: 64.000 karakter sınırına ulaşıldı (yaklaşık satır {s}..{} gösterildi, toplam {total_lines} satır / {total_chars} karakter). Devamını okumak için dosya_oku aracını start_line={} ve end_line={} ile çağır.]",
                                s + shown_lines.saturating_sub(1),
                                s + shown_lines,
                                (s + shown_lines + 399).min(total_lines)
                            )
                        } else {
                            out
                        }
                    } else if total_chars > MAX_READ_CHARS {
                        let head = truncate_utf8_chars(&txt, MAX_READ_CHARS);
                        let shown_lines = head.lines().count();
                        format!(
                            "{head}\n\n[KESİLDİ: Dosya büyük olduğu için ilk 64.000 karakter (~{shown_lines} satır) gösterildi. Toplam {total_lines} satır / {total_chars} karakter var. Kalanını okumak için dosya_oku aracını start_line={} ve end_line={} parametreleriyle kullan.]",
                            shown_lines + 1,
                            (shown_lines + 400).min(total_lines.max(shown_lines + 1))
                        )
                    } else {
                        txt
                    }
                }
                Err(e) => format!("Okuma hatası ({}): {e}", abs.display()),
            }
        }
        "dosya_duzenle" | "edit_file" => {
            let p_str = args.get("path").and_then(|v| v.as_str()).unwrap_or("").trim();
            let old_text = args.get("old_text").and_then(|v| v.as_str()).unwrap_or("");
            let new_text = args.get("new_text").and_then(|v| v.as_str()).unwrap_or("");
            let replace_all = args.get("replace_all").and_then(|v| v.as_bool()).unwrap_or(false);
            if p_str.is_empty() {
                return Some("Hata: path boş".to_string());
            }
            if old_text.is_empty() {
                return Some("Hata: old_text boş".to_string());
            }
            let abs = resolve_fs_tool_path(state, sid, p_str, false);
            if is_protected_windows_path(&abs) {
                return Some("Güvenlik engeli: Korumalı sistem veya sır dosyası düzenlenemez.".to_string());
            }
            if let Ok(sym_meta) = fs::symlink_metadata(&abs)
                && sym_meta.file_type().is_symlink()
            {
                return Some("Güvenlik engeli: Sembolik bağ (symlink) düzenlenemez.".to_string());
            }
            const MAX_FS_EDIT_BYTES: u64 = 16 * 1024 * 1024;
            if let Ok(meta) = fs::metadata(&abs)
                && meta.len() > MAX_FS_EDIT_BYTES {
                    return Some(format!(
                        "Hata: Düzenlenecek dosya çok büyük ({:.1} MB > 16 MB sınırı): {}",
                        (meta.len() as f64) / (1024.0 * 1024.0),
                        abs.display()
                    ));
                }
            let existing = match fs::read_to_string(&abs) {
                Ok(txt) => txt,
                Err(e) => return Some(format!("Okuma hatası ({}): {e}", abs.display())),
            };
            let count = existing.matches(old_text).count();
            if count == 0 {
                return Some(format!("Hata: old_text dosyada bulunamadı ({}).", abs.display()));
            }
            if count > 1 && !replace_all {
                return Some(format!(
                    "Hata: old_text dosyada {count} kez geçti; daha fazla bağlam ver veya replace_all: true kullan."
                ));
            }
            let start_line = existing
                .find(old_text)
                .map(|pos| existing[..pos].bytes().filter(|&b| b == b'\n').count() + 1)
                .unwrap_or(1);
            let old_line_cnt = old_text.lines().count().max(1);
            let new_line_cnt = new_text.lines().count().max(1);
            let end_line = start_line + new_line_cnt.saturating_sub(1);
            if let Err(e) = crate::v4::system::global_file_history().snapshot_before_edit(&abs) {
                eprintln!("[tools_fs] edit_file snapshot hatası ({}): {e}", abs.display());
            }
            let (updated, replaced_count) = if replace_all {
                (existing.replace(old_text, new_text), count)
            } else {
                (existing.replacen(old_text, new_text, 1), 1)
            };
            match atomic_write_text(&abs, &updated) {
                Ok(()) => {
                    let syntax_note = hooks::validate_file_syntax(p_str, &updated)
                        .map(|w| format!("\n[UYARI] {w}"))
                        .unwrap_or_default();
                    let mut diff_lines: Vec<String> = Vec::new();
                    for l in old_text.lines() {
                        diff_lines.push(format!("- {l}"));
                    }
                    for l in new_text.lines() {
                        diff_lines.push(format!("+ {l}"));
                    }
                    let line_label = if start_line == end_line {
                        format!("Satır {start_line}")
                    } else {
                        format!("Satır {start_line}–{end_line}")
                    };
                    let diff_block = format!(
                        "\n```diff\n--- {}\n+++ {}\n@@ -{start_line},{old_line_cnt} +{start_line},{new_line_cnt} @@ {line_label}\n{}\n```",
                        abs.display(),
                        abs.display(),
                        diff_lines.join("\n")
                    );
                    format!(
                        "Düzenlendi: {} ({line_label}, {replaced_count} değişiklik, {} bayt){syntax_note}{diff_block}",
                        abs.display(),
                        updated.len()
                    )
                }
                Err(e) => format!("Yazma hatası ({}): {e}", abs.display()),
            }
        }
        "dosya_ara" | "search_files" | "search_files_content" => {
            let query = args.get("query").or_else(|| args.get("pattern")).and_then(|v| v.as_str()).unwrap_or("").trim();
            if query.is_empty() {
                return Some("Hata: query boş".to_string());
            }
            let q_norm = query.to_lowercase().replace('\u{0307}', "");
            let root_arg = args.get("path").and_then(|v| v.as_str()).unwrap_or("").trim();
            let base = if root_arg.is_empty() {
                state.paths.root.clone()
            } else {
                let p = std::path::PathBuf::from(root_arg);
                if p.is_absolute() { p } else { state.paths.root.join(p) }
            };
            if is_protected_windows_path(&base) {
                return Some("Güvenlik engeli: Korumalı sistem veya sır dizininde arama yapılamaz.".to_string());
            }
            let ext_filter = args
                .get("ext")
                .and_then(|v| v.as_str())
                .map(|s| s.trim().trim_start_matches('.').to_ascii_lowercase())
                .filter(|s| !s.is_empty());
            let max_results = args
                .get("max_results")
                .and_then(|v| v.as_u64())
                .unwrap_or(200)
                .clamp(1, 2000) as usize;
            const SKIP_DIRS: &[&str] = &[
                ".git", "target", "node_modules", "_arsiv", "dist", "build", ".venv", "__pycache__",
            ];
            let mut stack = vec![base.clone()];
            let mut visited_dirs: std::collections::HashSet<PathBuf> = std::collections::HashSet::new();
            if let Ok(canon_base) = fs::canonicalize(&base) {
                visited_dirs.insert(canon_base);
            }
            let mut hits: Vec<String> = Vec::new();
            while let Some(dir) = stack.pop() {
                if hits.len() >= max_results {
                    break;
                }
                let Ok(entries) = fs::read_dir(&dir) else { continue };
                for entry in entries.flatten() {
                    if hits.len() >= max_results {
                        break;
                    }
                    let p = entry.path();
                    let fname = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
                    let Ok(ft) = entry.file_type() else { continue };
                    if ft.is_symlink() || is_protected_windows_path(&p) {
                        continue;
                    }
                    if ft.is_dir() {
                        if !fname.starts_with('.') && !SKIP_DIRS.contains(&fname)
                            && let Ok(canon) = fs::canonicalize(&p)
                                && visited_dirs.insert(canon) {
                                    stack.push(p);
                                }
                        continue;
                    }
                    if let Some(ref wanted_ext) = ext_filter {
                        let f_ext = p
                            .extension()
                            .and_then(|e| e.to_str())
                            .map(|e| e.to_ascii_lowercase())
                            .unwrap_or_default();
                        if f_ext != *wanted_ext {
                            continue;
                        }
                    }
                    let Ok(meta) = entry.metadata() else { continue };
                    if meta.len() == 0 || meta.len() > 10 * 1024 * 1024 {
                        continue;
                    }
                    let Ok(bytes) = fs::read(&p) else { continue };
                    if bytes.contains(&0) {
                        continue;
                    }
                    let Ok(text) = std::str::from_utf8(&bytes) else { continue };
                    let rel = p
                        .strip_prefix(&state.paths.root)
                        .unwrap_or(&p)
                        .to_string_lossy()
                        .to_string();
                    for (idx, line) in text.lines().enumerate() {
                        if line.to_lowercase().replace('\u{0307}', "").contains(&q_norm) {
                            let preview = truncate_utf8_chars(line.trim(), 400);
                            hits.push(format!("{rel}:{}: {preview}", idx + 1));
                            if hits.len() >= max_results {
                                break;
                            }
                        }
                    }
                }
            }
            if hits.is_empty() {
                format!("Eşleşme bulunamadı: {query}")
            } else {
                truncate_utf8_chars(&hits.join("\n"), 64000)
            }
        }
        "dosya_yaz" | "write_file" => {
            let p_str = args.get("path").and_then(|v| v.as_str()).unwrap_or("").trim();
            let content = args.get("content").and_then(|v| v.as_str()).unwrap_or("");
            if p_str.is_empty() {
                return Some("Hata: path boş".to_string());
            }
            let abs = resolve_fs_tool_path(state, sid, p_str, true);
            if is_protected_windows_path(&abs) {
                return Some("Güvenlik engeli: Korumalı sistem veya sır dosyasına yazılamaz.".to_string());
            }
            if let Ok(sym_meta) = fs::symlink_metadata(&abs)
                && sym_meta.file_type().is_symlink()
            {
                return Some("Güvenlik engeli: Sembolik bağ (symlink) üzerine yazılamaz.".to_string());
            }
            if let Some(parent) = abs.parent() {
                let _ = fs::create_dir_all(parent);
            }
            if let Ok(sym_meta) = fs::symlink_metadata(&abs)
                && sym_meta.is_file()
                && let Err(e) = crate::v4::system::global_file_history().snapshot_before_edit(&abs)
            {
                eprintln!("[tools_fs] write_file snapshot hatası ({}): {e}", abs.display());
            }
            match atomic_write_text(&abs, content) {
                Ok(()) => {
                    let syntax_note = hooks::validate_file_syntax(p_str, content)
                        .map(|w| format!("\n[UYARI] {w}"))
                        .unwrap_or_default();
                    format!("Yazıldı: {} ({} bayt){syntax_note}", abs.display(), content.len())
                }
                Err(e) => format!("Yazma hatası ({}): {e}", abs.display()),
            }
        }
        "dizin_listele" | "list_directory" => {
            let p_str = args.get("path").and_then(|v| v.as_str()).unwrap_or(".").trim();
            let target = std::path::PathBuf::from(p_str);
            let abs = if target.is_absolute() {
                target
            } else {
                state.paths.root.join(target)
            };
            if is_protected_windows_path(&abs) {
                return Some("Güvenlik engeli: Korumalı sistem dizini listelenemez.".to_string());
            }
            match fs::read_dir(&abs) {
                Ok(entries) => {
                    let mut rows = Vec::new();
                    for e in entries.flatten() {
                        let ep = e.path();
                        if is_protected_windows_path(&ep) {
                            continue;
                        }
                        let ft = if e.file_type().map(|t| t.is_dir()).unwrap_or(false) { "dir" } else { "file" };
                        let sz = e.metadata().map(|m| m.len()).unwrap_or(0);
                        rows.push(format!("{ft}\t{}\t{sz}", e.file_name().to_string_lossy()));
                    }
                    rows.sort();
                    if rows.is_empty() {
                        "(boş klasör)".to_string()
                    } else {
                        rows.join("\n")
                    }
                }
                Err(e) => format!("Dizin okuma hatası ({}): {e}", abs.display()),
            }
        }
        "directory_tree" => {
            let p_str = args.get("path").and_then(|v| v.as_str()).unwrap_or(".").trim();
            let max_depth = args
                .get("max_depth")
                .and_then(|v| v.as_u64())
                .map(|d| d as usize);
            let target = std::path::PathBuf::from(p_str);
            let abs = if target.is_absolute() {
                target
            } else {
                state.paths.root.join(target)
            };
            const SKIP_DIRS: &[&str] = &[".git", "target", "node_modules", "_arsiv", "dist", "build", ".venv", "__pycache__"];
            const MAX_TREE_ENTRIES: usize = 2_000;
            const MAX_TREE_CHARS: usize = 64_000;
            let mut lines: Vec<String> = Vec::new();
            let mut truncated = false;
            let mut visited: std::collections::HashSet<PathBuf> = std::collections::HashSet::new();
            if let Ok(canon_root) = fs::canonicalize(&abs) {
                visited.insert(canon_root);
            }
            fn walk_tree(
                dir: &Path,
                depth: usize,
                max_depth: Option<usize>,
                visited: &mut std::collections::HashSet<PathBuf>,
                lines: &mut Vec<String>,
                truncated: &mut bool,
            ) {
                if depth >= 128 || lines.len() >= MAX_TREE_ENTRIES {
                    if lines.len() >= MAX_TREE_ENTRIES {
                        *truncated = true;
                    }
                    return;
                }
                if let Some(limit) = max_depth
                    && depth > limit {
                        return;
                    }
                let Ok(entries) = fs::read_dir(dir) else { return };
                let mut sorted: Vec<_> = entries.flatten().collect();
                sorted.sort_by_key(|e| e.file_name());
                let indent = "  ".repeat(depth);
                for e in sorted {
                    if lines.len() >= MAX_TREE_ENTRIES {
                        *truncated = true;
                        return;
                    }
                    let p = e.path();
                    if is_protected_windows_path(&p) {
                        continue;
                    }
                    let name = e.file_name().to_string_lossy().to_string();
                    let Ok(ft) = e.file_type() else { continue };
                    if ft.is_symlink() {
                        lines.push(format!("{indent}{name} -> [symlink]"));
                        continue;
                    }
                    if ft.is_dir() {
                        if name.starts_with('.') || SKIP_DIRS.contains(&name.as_str()) {
                            continue;
                        }
                        lines.push(format!("{indent}{name}/"));
                        if let Ok(canon) = fs::canonicalize(&p)
                            && visited.insert(canon) {
                                walk_tree(&p, depth + 1, max_depth, visited, lines, truncated);
                            }
                    } else {
                        lines.push(format!("{indent}{name}"));
                    }
                }
            }
            if is_protected_windows_path(&abs) {
                "Güvenlik engeli: Korumalı sistem dizini taranamaz.".to_string()
            } else if !abs.is_dir() {
                format!("Dizin bulunamadı: {}", abs.display())
            } else {
                walk_tree(&abs, 0, max_depth, &mut visited, &mut lines, &mut truncated);
                if lines.is_empty() {
                    "(boş klasör)".to_string()
                } else {
                    if truncated {
                        lines.push(format!("[KESİLDİ: En fazla {MAX_TREE_ENTRIES} öğe gösterildi; daha dar bir path veya max_depth verin.]"));
                    }
                    truncate_utf8_chars(&lines.join("\n"), MAX_TREE_CHARS)
                }
            }
        }
        _ => return None,
    };
    Some(out)
}

#[cfg(test)]
mod security_tests {
    use super::is_protected_windows_path;
    use std::path::Path;

    #[test]
    fn protected_windows_path_blocks_windows_unc_ads_device_and_secret_configs() {
        assert!(is_protected_windows_path(Path::new(r"C:\Windows\System32\cmd.exe")));
        assert!(is_protected_windows_path(Path::new(r"\\.\PhysicalDrive0")));
        assert!(is_protected_windows_path(Path::new(r"\\127.0.0.1\C$\Windows\win.ini")));
        assert!(is_protected_windows_path(Path::new(r"\\?\UNC\attacker.invalid\share\secret.txt")));
        assert!(is_protected_windows_path(Path::new(r"C:relative.txt")));
        assert!(is_protected_windows_path(Path::new(r"C:\Users\serve\Minus\not.txt:evilstream")));
        assert!(is_protected_windows_path(Path::new(r"C:\Users\serve\Minus\data\auth.json")));
        assert!(is_protected_windows_path(Path::new(r"C:\Users\serve\Minus\data\auth.json.")));
        assert!(is_protected_windows_path(Path::new(r"C:\Users\serve\Minus\data\auth.json ")));
        assert!(is_protected_windows_path(Path::new(r"C:\Users\serve\Minus\data\cloud-providers.json.")));
        assert!(is_protected_windows_path(Path::new(r"C:\Users\serve\Minus\data\cloud-providers.json")));
        assert!(is_protected_windows_path(Path::new(r"C:\Users\serve\Minus\data\embed-config.json")));
        assert!(is_protected_windows_path(Path::new(r"C:\Users\serve\.ssh\id_rsa")));
        assert!(is_protected_windows_path(Path::new(r"C:\Users\serve\.aws\credentials")));
        assert!(is_protected_windows_path(Path::new(r"C:\Users\serve\.gnupg\secring.gpg")));
        assert!(is_protected_windows_path(Path::new(r"C:\Users\serve\.kube\config")));
        assert!(is_protected_windows_path(Path::new(r"C:\Users\serve\AppData\Local\Google\Chrome\User Data\Default\Cookies")));
        assert!(!is_protected_windows_path(Path::new(r"C:\Users\serve\Minus\README.md")));
    }
}

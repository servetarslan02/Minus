use super::*;

/// `read_file` bir görsel açtığında sonucunun başı; sohbet görselin kendisini modele buna bakarak ekler.
pub(super) const IMAGE_OPENED: &str = "Görsel dosyası yüklendi (";

/// Diske ya da ağa dokunmadan, yalnız yazılışına bakarak: ağ yolu, aygıt yolu, sürücü-göreli yol ya da gizli akış mı?
/// Ağ yolunda "dosya var mı" diye sormak bile Windows'un o sunucuya oturum bilgisiyle bağlanmasına yeter; bu yüzden
/// dışarıdan gelen yola bakmadan önce çağrılır.
pub(crate) fn is_forbidden_path_form(path: &Path) -> bool {
    let raw = path.to_string_lossy().replace('/', "\\");
    // Aygıt yolları (`\\.\`), UNC ağ yolları (`\\server\...`) ve sürücü-göreli yollar (`C:foo`) engellenir.
    if raw.starts_with("\\\\.\\") || raw.starts_with("\\??\\") || (raw.starts_with("\\\\") && !raw.starts_with("\\\\?\\")) {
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
    colon_check.contains(':')
}

pub(crate) fn is_protected_windows_path(path: &Path) -> bool {
    if is_forbidden_path_form(path) {
        return true;
    }
    let raw = path.to_string_lossy().replace('/', "\\");
    let raw_low = raw.to_ascii_lowercase();
    if raw_low == "\\etc\\shadow"
        || raw_low.starts_with("\\etc\\shadow\\")
        || raw_low.starts_with("\\proc\\")
    {
        return true;
    }
    // Symlink / NTFS directory junction kaçışını yakalamak için mevcut en derin atayı kanonikleştir.
    // Her çağrıda diske gidildiği için klasör gezerken `is_protected_entry` kullanılır.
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

    is_protected_entry(&check_path)
}

/// Yolun kendisine bakar, diske gitmez. Gerçek yolu bilinen bir klasörün içindekiler için yeterlidir; bağlantılar
/// (symlink, junction) için `is_protected_windows_path` gerekir.
fn is_protected_entry(check_path: &Path) -> bool {
    use std::path::Component;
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
    // Minus kimlik doğrulama, bulut anahtarı, DB ve evrensel sır dosyalarını ajan/medya erişiminden koru
    // (Win32 sonda nokta/boşluk normalizasyonu bypass'ına karşı trim_end_matches uygulanır)
    if stripped == "/etc/shadow"
        || stripped.starts_with("/etc/shadow")
        || stripped.starts_with("/proc/")
        || stripped.starts_with("\\etc\\shadow")
        || stripped.starts_with("\\proc\\")
    {
        return true;
    }
    // Herhangi bir yol segmentinde Windows ayrılmış aygıt adlarını (CON, PRN, AUX, NUL, COM1..9, LPT1..9) engelle
    for seg in stripped.split('\\') {
        let seg_trim = seg.trim_end_matches(['.', ' ']);
        if seg_trim.is_empty() {
            continue;
        }
        let stem = seg_trim.split('.').next().unwrap_or("");
        if matches!(
            stem,
            "con"
                | "prn"
                | "aux"
                | "nul"
                | "com1"
                | "com2"
                | "com3"
                | "com4"
                | "com5"
                | "com6"
                | "com7"
                | "com8"
                | "com9"
                | "lpt1"
                | "lpt2"
                | "lpt3"
                | "lpt4"
                | "lpt5"
                | "lpt6"
                | "lpt7"
                | "lpt8"
                | "lpt9"
        ) {
            return true;
        }
    }
    let file_name = norm
        .file_name()
        .and_then(|n| n.to_str())
        .map(|n| n.trim_end_matches(['.', ' ']).to_ascii_lowercase())
        .unwrap_or_default();

    file_name == ".env"
        || file_name.starts_with(".env.")
        || file_name.ends_with(".pem")
        || file_name.ends_with(".key")
        || file_name.ends_with(".pfx")
        || file_name.ends_with(".p12")
        || file_name.ends_with(".kdbx")
        || matches!(
            file_name.as_str(),
            ".npmrc"
                | ".netrc"
                | ".git-credentials"
                | "id_rsa"
                | "id_ed25519"
                | "auth.json"
                | "cloud-providers.json"
                | "embed-config.json"
                | "minus-memory.db"
                | "web-session.db"
                | "session.db"
        )
}

pub(super) fn sandbox_category_for_file(filename: &str) -> &'static str {
    let ext = Path::new(filename)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "py" | "js" | "jsx" | "ts" | "tsx" | "rs" | "ps1" | "sh" | "cs" | "cpp" | "c" | "h" | "go" | "java" => "kodlar",
        "png" | "jpg" | "jpeg" | "webp" | "svg" | "gif" | "glb" | "gltf" | "fbx" | "obj" | "stl" | "ply" | "3mf" | "avif" | "mp4" | "webm" | "mov" | "mkv" | "wav" | "mp3" | "ogg" | "m4a" | "opus" | "flac" => "medya",
        "csv" | "json" | "tsv" | "xlsx" | "xml" | "yaml" | "yml" => "veriler",
        _ => "belgeler",
    }
}

pub(super) fn resolve_fs_tool_path(state: &AppState, sid: Option<&str>, p_str: &str, is_write: bool) -> PathBuf {
    let target = std::path::PathBuf::from(p_str);
    if target.is_absolute() {
        let chat = sid.filter(|_| is_write && !target.exists()).and_then(|s| session_sandbox_dir(&state.paths.root, s));
        return chat.and_then(|folder| agent_mcp_bridge::into_chat_folder(&state.paths.root, &folder, &target)).unwrap_or(target);
    }
    let in_ws = session_workspace(state, sid).join(&target);
    // Yalnızca adı verilen yeni dosya türüne göre alt klasöre konur; kökte zaten varsa yerinde kalır.
    if !in_ws.exists()
        && !p_str.contains(['/', '\\'])
        && let Some(sb) = sid.and_then(|s| session_sandbox_dir(&state.paths.root, s))
    {
        let sorted = sb.join(sandbox_category_for_file(p_str)).join(p_str);
        if is_write || sorted.exists() {
            return sorted;
        }
    }
    in_ws
}

/// Dosya yolunu normalize eder ve yalnızca korumalı sistem/sır/ayrılmış aygıt yollarını engeller.
/// PC genelinde tüm normal klasörlere (okuma, yazma, düzenleme, arama, listeleme) izin verir.
/// Yolu `\\?\` öneki olmadan gösterir.
pub(super) fn shown(p: &Path) -> String {
    minus_tools::search::display_path(p, Path::new(""))
}

pub(super) fn resolve_and_confine_fs_path(
    state: &AppState,
    sid: Option<&str>,
    p_str: &str,
    is_write: bool,
) -> Result<PathBuf, String> {
    let candidate = resolve_fs_tool_path(state, sid, p_str, is_write);
    if is_protected_windows_path(&candidate) {
        return Err("Güvenlik engeli: Korumalı sistem, sır veya ayrılmış aygıt yoluna erişilemez.".to_string());
    }
    let mut probe = candidate.as_path();
    while !probe.exists() {
        match probe.parent() {
            Some(p) if p != probe => probe = p,
            _ => break,
        }
    }
    let resolved = if probe.exists() {
        let canon_ancestor = fs::canonicalize(probe)
            .map_err(|e| format!("Yol doğrulanamadı ({}): {e}", candidate.display()))?;
        let rel_tail = candidate.strip_prefix(probe).unwrap_or_else(|_| Path::new(""));
        let mut out = canon_ancestor;
        for comp in rel_tail.components() {
            match comp {
                std::path::Component::CurDir => {}
                std::path::Component::ParentDir => {
                    out.pop();
                }
                std::path::Component::Normal(c) => out.push(c),
                _ => {
                    return Err("Güvenlik engeli: Geçersiz yol bileşeni.".to_string());
                }
            }
        }
        out
    } else {
        candidate
    };
    if is_protected_windows_path(&resolved) {
        return Err("Güvenlik engeli: Korumalı sistem, sır veya ayrılmış aygıt yoluna erişilemez.".to_string());
    }
    Ok(resolved)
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
        "read_file" => {
            let p_str = args.get("path").and_then(|v| v.as_str()).unwrap_or("").trim();
            if p_str.is_empty() {
                return Some("Hata: path boş".to_string());
            }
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
            let ext_lower = abs
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            if matches!(ext_lower.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp") {
                return Some(match fs::metadata(&abs) {
                    Ok(meta) => {
                        let ps = shown(&abs).to_string();
                        format!(
                            "{IMAGE_OPENED}{} bayt): {ps}\n\n![Görsel]({ps})",
                            meta.len()
                        )
                    }
                    Err(e) => format!("Okuma hatası (görsel, {}): {e}", shown(&abs)),
                });
            }
            if is_document(&abs) {
                let start_opt = args.get("start_line").and_then(|v| v.as_u64()).map(|n| n as usize);
                let end_opt = args.get("end_line").and_then(|v| v.as_u64()).map(|n| n as usize);
                return Some(read_pdf_text_with_slice(&abs, start_opt, end_opt));
            }
            const MAX_FS_READ_BYTES: u64 = 16 * 1024 * 1024;
            let start_opt = args.get("start_line").and_then(|v| v.as_u64()).map(|n| n as usize);
            let end_opt = args.get("end_line").and_then(|v| v.as_u64()).map(|n| n as usize);
            const MAX_READ_CHARS: usize = 64_000;
            if fs::metadata(&abs).is_ok_and(|meta| meta.len() > MAX_FS_READ_BYTES) {
                return Some(read_lines_of_big_file(&abs, start_opt.unwrap_or(1).max(1), end_opt, MAX_READ_CHARS));
            }
            let txt = match fs::read(&abs) {
                Ok(bytes) => match decode_text_bytes(&bytes) {
                    Some(s) => s,
                    None => return Some(format!("Hata: İkili (binary) dosya metin olarak okunamaz: {}", shown(&abs))),
                },
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    return Some(format!("Hata: Dosya yok: {}{}", shown(&abs), similar_paths(&abs, &session_workspace(state, sid))));
                }
                Err(e) => return Some(format!("Okuma hatası ({}): {e}", shown(&abs))),
            };
            if start_opt.is_some() || end_opt.is_some() {
                let req_s = start_opt.unwrap_or(1).max(1);
                let req_e = end_opt.unwrap_or(usize::MAX).max(req_s);
                let all_lines: Vec<&str> = txt.lines().collect();
                let total_lines = all_lines.len();
                let total_chars = txt.chars().count();
                if total_lines == 0 {
                    return Some("[Satır 0..0 / Toplam 0]\n(boş dosya)".to_string());
                }
                if req_s > total_lines {
                    return Some(format!(
                        "[Satır {req_s}..{req_s} / Toplam {total_lines}]\n(istenen başlangıç satırı dosya sonunu aşıyor)"
                    ));
                }
                let actual_e = req_e.min(total_lines);
                let header = format!("[Satır {req_s}..{actual_e} / Toplam {total_lines}]\n");
                let mut out = header;
                let mut out_chars = out.chars().count();
                let mut shown_lines: usize = 0;
                let mut truncated = false;
                for (offset, text) in all_lines[req_s - 1..actual_e].iter().enumerate() {
                    let ln = req_s + offset;
                    let formatted = format!("{ln}: {text}\n");
                    let fc = formatted.chars().count();
                    if out_chars + fc > MAX_READ_CHARS {
                        if shown_lines == 0 {
                            let avail = MAX_READ_CHARS.saturating_sub(out_chars);
                            out.push_str(&truncate_utf8_chars(&formatted, avail));
                            shown_lines = 1;
                        }
                        truncated = true;
                        break;
                    }
                    out.push_str(&formatted);
                    out_chars += fc;
                    shown_lines += 1;
                }
                if truncated {
                    let last_shown = req_s + shown_lines.saturating_sub(1);
                    let next_s = (last_shown + 1).min(total_lines);
                    let next_e = (next_s + 399).min(total_lines);
                    format!(
                        "{out}\n[KESİLDİ: 64.000 karakter sınırına ulaşıldı (satır {req_s}..{last_shown} gösterildi, toplam {total_lines} satır / {total_chars} karakter). Devamını okumak için read_file aracını start_line={next_s} ve end_line={next_e} ile çağır.]"
                    )
                } else {
                    out
                }
            } else {
                let total_lines = txt.lines().count();
                let total_chars = txt.chars().count();
                if total_chars > MAX_READ_CHARS {
                    let raw_head = truncate_utf8_chars(&txt, MAX_READ_CHARS);
                    let (head, shown_lines) = match raw_head.rfind('\n') {
                        Some(nl) => {
                            let clean_head = &raw_head[..nl];
                            let cnt = clean_head.split('\n').count();
                            (clean_head, cnt)
                        }
                        None => (raw_head.as_str(), 1),
                    };
                    let next_s = (shown_lines + 1).min(total_lines.max(1));
                    let next_e = (next_s + 399).min(total_lines.max(next_s));
                    format!(
                        "{head}\n\n[KESİLDİ: Dosya büyük olduğu için ilk {shown_lines} tam satır (≤ 64.000 karakter) gösterildi. Toplam {total_lines} satır / {total_chars} karakter var. Kalanını okumak için read_file aracını start_line={next_s} ve end_line={next_e} parametreleriyle kullan.]"
                    )
                } else {
                    txt
                }
            }
        }
        "edit_file" => {
            let p_str = args.get("path").and_then(|v| v.as_str()).unwrap_or("").trim();
            let old_text = args.get("old_text").and_then(|v| v.as_str()).unwrap_or("");
            // Eksik new_text silme sayılmaz; çağrı yarım gelmiş olabilir.
            let Some(new_text) = args.get("new_text").and_then(|v| v.as_str()) else {
                return Some("Hata: new_text verilmedi, dosyaya dokunulmadı. Silmek için new_text: \"\" yaz.".to_string());
            };
            let replace_all = args.get("replace_all").and_then(|v| v.as_bool()).unwrap_or(false);
            if p_str.is_empty() {
                return Some("Hata: path boş".to_string());
            }
            if old_text.is_empty() {
                return Some("Hata: old_text boş".to_string());
            }
            let raw_candidate = resolve_fs_tool_path(state, sid, p_str, false);
            if let Ok(sym_meta) = fs::symlink_metadata(&raw_candidate)
                && sym_meta.file_type().is_symlink()
            {
                return Some("Güvenlik engeli: Sembolik bağ (symlink) düzenlenemez.".to_string());
            }
            let abs = match resolve_and_confine_fs_path(state, sid, p_str, false) {
                Ok(p) => p,
                Err(e) => return Some(e),
            };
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
                        shown(&abs)
                    ));
                }
            let bytes = match fs::read(&abs) {
                Ok(b) => b,
                Err(e) => return Some(format!("Okuma hatası ({}): {e}", shown(&abs))),
            };
            let Some((existing, encoding)) = TextEncoding::decode(&bytes) else {
                return Some(format!("Hata: Metin dosyası değil, düzenlenemez: {}", shown(&abs)));
            };
            let (mut match_spans, mut match_mode) = find_edit_spans(&existing, old_text);
            // Model read_file çıktısındaki "12: " satır numaralarını da kopyaladıysa onları atıp yeniden dene.
            let unnumbered = if match_spans.is_empty() { strip_line_numbers(old_text) } else { None };
            let unnumbered_new;
            let (old_text, new_text) = match &unnumbered {
                Some(clean) => {
                    (match_spans, match_mode) = find_edit_spans(&existing, clean);
                    unnumbered_new = strip_numbers_near(new_text, old_text);
                    (clean.as_str(), unnumbered_new.as_str())
                }
                None => (old_text, new_text),
            };
            let count = match_spans.len();
            if count == 0 {
                let diag = build_edit_not_found_diagnostic(&existing, old_text, &abs);
                return Some(diag);
            }
            if count > 1 && !replace_all {
                let line_nums: Vec<String> = match_spans
                    .iter()
                    .take(8)
                    .map(|&(pos, _)| (existing[..pos].bytes().filter(|&b| b == b'\n').count() + 1).to_string())
                    .collect();
                return Some(format!(
                    "Hata: old_text dosyada {count} kez geçti (Satır: {}); daha fazla çevre satırı (bağlam) ver veya replace_all: true kullan.",
                    line_nums.join(", ")
                ));
            }
            let crlf_lines = existing.matches("\r\n").count();
            let file_uses_crlf = crlf_lines * 2 > existing.matches('\n').count();
            // Birebir eşleşmede de satır sonu dosyanınkine uyar; yoksa CRLF dosyaya LF satırlar karışırdı.
            let effective_new_text = if match_mode != EditMatchMode::Exact || file_uses_crlf && !old_text.replace("\r\n", "").contains('\n') {
                normalize_eol_for_file(new_text, file_uses_crlf)
            } else {
                new_text.to_string()
            };
            let new_line_cnt = effective_new_text.lines().count().max(1);
            let affected_spans: &[(usize, usize)] = if replace_all {
                &match_spans
            } else {
                &match_spans[..1]
            };
            let match_lines: Vec<usize> = affected_spans
                .iter()
                .map(|&(pos, _)| existing[..pos].bytes().filter(|&b| b == b'\n').count() + 1)
                .collect();
            let mut updated = String::with_capacity(existing.len() + effective_new_text.len());
            let mut cursor = 0usize;
            let mut replacements: Vec<String> = Vec::new();
            for &(s, e) in affected_spans {
                if s >= cursor && e <= existing.len() && s <= e {
                    updated.push_str(&existing[cursor..s]);
                    let replacement = if match_mode == EditMatchMode::LineTrimmed { fit_indentation(&existing[s..e], old_text, &effective_new_text) } else { effective_new_text.clone() };
                    updated.push_str(&replacement);
                    if replacements.len() < 3 {
                        replacements.push(replacement);
                    }
                    cursor = e;
                }
            }
            updated.push_str(&existing[cursor..]);
            let replaced_count = affected_spans.len();
            let Some(encoded) = encoding.encode(&updated) else {
                return Some("Hata: Yeni metin dosyanın ANSI (Windows-1254) kodlamasında yazılamıyor; dosyayı UTF-8 olarak write_file ile yeniden yaz.".to_string());
            };
            match write_with_history(state, sid, &abs, &encoded) {
                Ok(()) => {
                    let syntax_note = hooks::validate_file_syntax(p_str, &updated)
                        .map(|w| format!("\n[UYARI] {w}"))
                        .unwrap_or_default();
                    // Aynı değişiklik birçok yerde yapıldıysa ilk birkaçı gösterilir; hepsinin satırı başlıkta yazar.
                    const SHOWN_EDITS: usize = 3;
                    let mut hunks: Vec<String> = Vec::new();
                    let mut shift = 0isize;
                    for ((&(start, end), replacement), &line) in affected_spans.iter().zip(&replacements).zip(&match_lines) {
                        let from = existing[..start].rfind('\n').map_or(0, |i| i + 1);
                        let to = if existing[..end].ends_with('\n') { end } else { existing[end..].find('\n').map_or(existing.len(), |i| end + i) };
                        let after = format!("{}{replacement}{}", &existing[from..start], &existing[end..to]);
                        let new_line = line.saturating_add_signed(shift);
                        hunks.extend(minus_tools::line_diff::hunks(&existing[from..to], &after, (line, new_line)));
                        shift += replacement.matches('\n').count() as isize - existing[start..end].matches('\n').count() as isize;
                    }
                    if affected_spans.len() > SHOWN_EDITS {
                        hunks.push(format!("… (+{} yerde aynı değişiklik)", affected_spans.len() - SHOWN_EDITS));
                    }
                    let line_label = if match_lines.len() == 1 {
                        let s = match_lines[0];
                        let e = s + new_line_cnt.saturating_sub(1);
                        if s == e {
                            format!("Satır {s}")
                        } else {
                            format!("Satır {s}–{e}")
                        }
                    } else {
                        let preview: Vec<String> = match_lines.iter().take(10).map(|n| n.to_string()).collect();
                        if match_lines.len() > 10 {
                            format!("Satır {}, … (+{})", preview.join(", "), match_lines.len() - 10)
                        } else {
                            format!("Satır {}", preview.join(", "))
                        }
                    };
                    let diff_block = format!(
                        "\n```diff\n{}\n```",
                        hunks.join("\n")
                    );
                    format!(
                        "Düzenlendi: {} ({line_label}, {replaced_count} değişiklik, {} bayt){syntax_note}{diff_block}",
                        shown(&abs),
                        updated.len()
                    )
                }
                Err(e) => format!("Yazma hatası ({}): {e}", shown(&abs)),
            }
        }
        "search_files" | "search_files_content" => search_files_tool(state, sid, args),
        "find_files" => {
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
        }
        "write_file" => {
            let p_str = args.get("path").and_then(|v| v.as_str()).unwrap_or("").trim();
            if p_str.is_empty() {
                return Some("Hata: path boş".to_string());
            }
            // Eksik alan boş metin sayılmaz; dosyayı sıfırlardı.
            let Some(content) = args.get("content").and_then(|v| v.as_str()) else {
                return Some("Hata: content verilmedi, dosyaya dokunulmadı. Boş dosya için content: \"\" yaz.".to_string());
            };
            let abs = match resolve_and_confine_fs_path(state, sid, p_str, true) {
                Ok(p) => p,
                Err(e) => return Some(e),
            };
            if let Ok(sym_meta) = fs::symlink_metadata(&abs)
                && sym_meta.file_type().is_symlink()
            {
                return Some("Güvenlik engeli: Sembolik bağ (symlink) üzerine yazılamaz.".to_string());
            }
            if let Some(parent) = abs.parent()
                && let Err(e) = fs::create_dir_all(parent)
            {
                return Some(format!("Klasör oluşturulamadı ({}): {e}", shown(parent)));
            }
            match write_with_history(state, sid, &abs, &encode_like_existing(&abs, content)) {
                Ok(()) => {
                    let syntax_note = hooks::validate_file_syntax(p_str, content)
                        .map(|w| format!("\n[UYARI] {w}"))
                        .unwrap_or_default();
                    format!("Yazıldı: {} ({} bayt){syntax_note}", shown(&abs), content.len())
                }
                Err(e) => format!("Yazma hatası ({}): {e}", shown(&abs)),
            }
        }
        "list_directory" => {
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
        }
        "directory_tree" => {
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
        }
        _ => return None,
    };
    Some(out)
}

/// Ağaçtaki bir klasör. Gizli ve üretilmiş klasörler hiç girmez.
#[derive(Default)]
struct TreeDir {
    dirs: Vec<(String, TreeDir)>,
    files: Vec<String>,
    /// Alt klasörlerdekiler dahil dosya sayısı.
    total: usize,
}

const TREE_MAX_LINES: usize = 400;
const TREE_MAX_ENTRIES: usize = 20_000;

/// Klasör ağacı. Büyük klasörde baştaki dallar bütün yeri kaplamaz: her klasörün ilk dosyaları ve kalanların sayısı
/// gösterilir, yine sığmazsa derin klasörler sayıya iner.
fn directory_tree(root: &Path, max_depth: Option<usize>) -> String {
    let mut left = TREE_MAX_ENTRIES;
    let tree = read_tree(root, 0, max_depth.unwrap_or(64).min(64), &mut left);
    if tree.dirs.is_empty() && tree.files.is_empty() {
        return "(boş klasör)".to_string();
    }
    let mut lines = Vec::new();
    for (files, depth) in [(usize::MAX, 64), (30, 64), (12, 64), (6, 64), (6, 4), (4, 3), (4, 2), (4, 1), (4, 0)] {
        lines.clear();
        render_tree(&tree, 0, files, depth, &mut lines);
        if lines.len() <= TREE_MAX_LINES {
            break;
        }
    }
    if lines.len() > TREE_MAX_LINES {
        let more = lines.len() - TREE_MAX_LINES;
        lines.truncate(TREE_MAX_LINES);
        lines.push(format!("[KESİLDİ: {more} satır daha var; daha dar bir path ver.]"));
    }
    if left == 0 {
        lines.push(format!("[Klasör çok büyük: ilk {TREE_MAX_ENTRIES} öğe sayıldı, sayılar eksik olabilir. Daha dar bir path ver.]"));
    }
    lines.join("\n")
}

fn read_tree(dir: &Path, depth: usize, max_depth: usize, left: &mut usize) -> TreeDir {
    const SKIP_DIRS: &[&str] = &[".git", "target", "node_modules", "_arsiv", "dist", "build", ".venv", "__pycache__"];
    let mut tree = TreeDir::default();
    let Ok(entries) = fs::read_dir(dir) else { return tree };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let path = e.path();
        let Ok(kind) = e.file_type() else { continue };
        if *left == 0 || if kind.is_symlink() { is_protected_windows_path(&path) } else { is_protected_entry(&path) } {
            continue;
        }
        let name = e.file_name().to_string_lossy().to_string();
        if kind.is_dir() {
            if name.starts_with('.') || SKIP_DIRS.contains(&name.as_str()) {
                continue;
            }
            *left -= 1;
            // Gerçek klasörlerin içinde dolaşıldığı için (bağlantılar izlenmez) döngü oluşmaz.
            let sub = if depth < max_depth { read_tree(&path, depth + 1, max_depth, left) } else { TreeDir::default() };
            tree.total += sub.total;
            tree.dirs.push((name, sub));
        } else {
            *left -= 1;
            tree.total += 1;
            tree.files.push(if kind.is_symlink() { format!("{name} -> [symlink]") } else { name });
        }
    }
    tree
}

fn render_tree(tree: &TreeDir, depth: usize, files: usize, max_depth: usize, lines: &mut Vec<String>) {
    let indent = "  ".repeat(depth);
    for (name, sub) in &tree.dirs {
        if depth < max_depth || sub.total == 0 {
            lines.push(format!("{indent}{name}/"));
            render_tree(sub, depth + 1, files, max_depth, lines);
        } else {
            lines.push(format!("{indent}{name}/ ({} dosya)", sub.total));
        }
    }
    let shown = if tree.files.len() <= files.saturating_add(1) { tree.files.len() } else { files };
    lines.extend(tree.files[..shown].iter().map(|f| format!("{indent}{f}")));
    if shown < tree.files.len() {
        lines.push(format!("{indent}… {} dosya daha", tree.files.len() - shown));
    }
}

#[cfg(test)]
mod folder_listing_tests {
    use super::*;

    #[test]
    fn a_big_tree_shows_every_branch_and_counts_the_rest() {
        let (state, root) = super::super::tests::make_test_state("agac");
        for d in 0..12 {
            let dir = root.join(format!("bolum{d:02}")).join("ic");
            fs::create_dir_all(&dir).unwrap();
            for f in 0..90 {
                fs::write(dir.join(format!("d{f:02}.txt")), "").unwrap();
            }
        }
        fs::create_dir_all(root.join("node_modules")).unwrap();
        fs::write(root.join("zz_son.txt"), "").unwrap();
        let tree = |args: Value| try_exec_fs_tool(&state, "directory_tree", &args).unwrap();
        let path = root.to_string_lossy().to_string();
        let out = tree(json!({ "path": path }));
        assert!(out.contains("bolum11/") && out.contains("zz_son.txt") && out.contains(" dosya daha"), "{out}");
        assert!(out.lines().count() <= TREE_MAX_LINES + 2 && !out.contains("node_modules"));
        let shallow = tree(json!({ "path": path, "max_depth": 0 }));
        assert!(shallow.contains("bolum03/") && !shallow.contains("ic/"), "{shallow}");
        let one = tree(json!({ "path": root.join("bolum00") }));
        assert_eq!(one.lines().filter(|l| l.contains(".txt")).count(), 90, "sığan klasör eksiksiz gösterilir");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_crowded_folder_lists_its_first_names_in_order() {
        let (state, root) = super::super::tests::make_test_state("kalabalik");
        let dir = root.join("k");
        fs::create_dir_all(&dir).unwrap();
        for i in (0..600).rev() {
            fs::write(dir.join(format!("d{i:03}.txt")), "x").unwrap();
        }
        fs::write(dir.join("auth.json"), "sır").unwrap();
        let out = try_exec_fs_tool(&state, "list_directory", &json!({ "path": dir })).unwrap();
        let names: Vec<&str> = out.lines().filter_map(|l| l.split('\t').nth(1)).collect();
        assert_eq!((names.len(), names[0], names[249]), (250, "d000.txt", "d249.txt"));
        assert!(out.contains("600 öğeden") && !out.contains("auth.json"), "{}", &out[out.len() - 200..]);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn secrets_stay_hidden_from_search_and_find() {
        let (state, root) = super::super::tests::make_test_state("gizli_ara");
        fs::create_dir_all(root.join(".ssh")).unwrap();
        for f in ["auth.json", ".env", "anahtar.pem", ".ssh/config", "acik.txt"] {
            fs::write(root.join(f), "ARANAN").unwrap();
        }
        let path = root.to_string_lossy().to_string();
        for (tool, args) in [("search_files", json!({"path": path, "query": "aranan"})), ("find_files", json!({"path": path, "pattern": "*"})), ("directory_tree", json!({"path": path}))] {
            let out = try_exec_fs_tool(&state, tool, &args).unwrap();
            assert!(out.contains("acik.txt"), "{tool}: {out}");
            for secret in ["auth.json", ".env", "anahtar.pem", "config"] {
                assert!(!out.contains(secret), "{tool} {secret}: {out}");
            }
        }
        let _ = fs::remove_dir_all(root);
    }
}

/// Satırın en çok `limit` baytını `line` içine alır, kalanını okuyup atar. Atılan bayt sayısını, dosya bittiyse `None` döner.
fn read_line_start(reader: &mut impl std::io::BufRead, limit: usize, line: &mut Vec<u8>) -> Option<u64> {
    line.clear();
    let mut skipped = 0;
    while let Ok(buffer) = reader.fill_buf() && !buffer.is_empty() {
        let end = buffer.iter().position(|b| *b == b'\n');
        let used = end.map_or(buffer.len(), |i| i + 1);
        let kept = used.min(limit - line.len());
        line.extend_from_slice(&buffer[..kept]);
        skipped += (used - kept) as u64;
        reader.consume(used);
        if end.is_some() {
            break;
        }
    }
    (!line.is_empty()).then_some(skipped)
}

/// Belleğe alınmayacak kadar büyük dosyanın istenen satırlarını akışla okur.
fn read_lines_of_big_file(path: &Path, start: usize, end: Option<usize>, max_chars: usize) -> String {
    use std::io::BufRead;
    let file = match fs::File::open(path) {
        Ok(f) => f,
        Err(e) => return format!("Okuma hatası ({}): {e}", shown(path)),
    };
    let size = file.metadata().map_or(0, |m| m.len());
    let mut reader = std::io::BufReader::with_capacity(1 << 20, file);
    if reader.fill_buf().is_ok_and(|head| head[..head.len().min(8_192)].contains(&0)) {
        return format!("Hata: İkili (binary) ya da UTF-16 dosya bu boyutta ({} MB) metin olarak okunamaz: {}", size >> 20, shown(path));
    }
    let end = end.unwrap_or(usize::MAX).max(start);
    let (mut out, mut chars, mut shown_to, mut total) = (String::new(), 0usize, 0usize, 0usize);
    let (mut line, mut full) = (Vec::new(), false);
    // Son satır satır sonu olmadan bitebilir.
    let mut open_line = false;
    loop {
        // Gösterilmeyecek satırlar yalnız sayılır.
        if total + 1 < start || full || total >= end {
            let Ok(buffer) = reader.fill_buf() else { break };
            if buffer.is_empty() {
                break;
            }
            let wanted = if full || total >= end { usize::MAX } else { start - 1 - total };
            let mut used = buffer.len();
            let mut seen = 0;
            for (i, _) in buffer.iter().enumerate().filter(|(_, b)| **b == b'\n') {
                seen += 1;
                if seen == wanted {
                    used = i + 1;
                    break;
                }
            }
            total += seen;
            open_line = buffer[used - 1] != b'\n';
            reader.consume(used);
            continue;
        }
        open_line = false;
        // Gösterilemeyecek kadarı belleğe alınmaz.
        let Some(skipped) = read_line_start(&mut reader, max_chars * 4, &mut line) else { break };
        total += 1;
        let kept = line.len() as u64;
        if skipped > 0 && let Err(e) = std::str::from_utf8(&line) && e.error_len().is_none() {
            // Yarıda kalan harf, satırın başka bir kodlamada sanılmasına yol açardı.
            line.truncate(e.valid_up_to());
        }
        let text = decode_text_bytes(&line).unwrap_or_else(|| String::from_utf8_lossy(&line).replace('\0', "\u{FFFD}"));
        let text = text.trim_end_matches(['\r', '\n']);
        if skipped > 0 {
            let room = max_chars.saturating_sub(200);
            let start: String = text.chars().take(room).collect();
            let row = format!("{total}: {start}\n[KESİLDİ: {total}. satır {} KB, yalnız başı gösterildi. Aradığın bir şey varsa search_files kullan.]\n", (kept + skipped) >> 10);
            if shown_to == 0 {
                out.push_str(&row);
                shown_to = total;
            }
            full = true;
            continue;
        }
        let row = format!("{total}: {text}\n");
        let length = row.chars().count();
        if chars + length > max_chars {
            full = true;
            if shown_to > 0 {
                continue;
            }
            out.push_str(&truncate_utf8_chars(&row, max_chars));
        } else {
            out.push_str(&row);
        }
        chars += length;
        shown_to = total;
    }
    total += usize::from(open_line);
    if shown_to == 0 {
        return format!("[Satır {start}..{start} / Toplam {total}]\n(istenen başlangıç satırı dosya sonunu aşıyor)");
    }
    let more = if shown_to < total.min(end) { format!("\n[KESİLDİ: devamı için start_line={} ver. Aradığın bir şey varsa önce search_files kullan.]", shown_to + 1) } else { String::new() };
    format!("[Satır {start}..{shown_to} / Toplam {total}]\n{out}{more}")
}

/// Bulunamayan dosya için öneri: aynı klasörde adı benzeyenler, yoksa çalışma klasöründe aynı adlılar.
fn similar_paths(missing: &Path, workspace: &Path) -> String {
    let name = missing.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    let mut close: Vec<(usize, String)> = Vec::new();
    if let Some(entries) = missing.parent().and_then(|p| fs::read_dir(p).ok()) {
        for entry in entries.flatten().take(2_000) {
            let found = entry.file_name().to_string_lossy().to_string();
            let low = found.to_lowercase();
            let stem = |s: &str| s.rsplit_once('.').map_or(s.to_string(), |(a, _)| a.to_string());
            let distance = if stem(&low) == stem(&name) { 1 } else { edit_distance(&low, &name) };
            if distance <= (name.chars().count() / 4).clamp(1, 4) && !is_protected_windows_path(&entry.path()) {
                close.push((distance, shown(&entry.path())));
            }
        }
    }
    close.sort();
    let mut found: Vec<String> = close.into_iter().take(3).map(|(_, p)| p).collect();
    if found.is_empty() && !name.is_empty() && workspace.is_dir() {
        // Ad glob sayılmasın; köşeli parantezli adlar az, onlarda öneri verilmez.
        let exact = (!name.contains(['*', '?', '[', '{'])).then(|| minus_tools::search::find_files(workspace, Path::new(""), &format!("**/{name}"), 3, protected_path_filter()).ok()).flatten();
        found = exact.unwrap_or_default().lines().filter_map(|l| l.split_once('\t')).map(|(p, _)| p.to_string()).collect();
    }
    if !found.is_empty() {
        return format!(". Bunu mu aradın: {}", found.join(", "));
    }
    // Yakın ad yok: var olan en yakın klasörde ne olduğu söylenir ki model bir sonraki adı da tahmin etmesin.
    const SHOWN: usize = 30;
    let listing = missing.ancestors().skip(1).find(|p| p.is_dir()).filter(|p| p.parent().is_some()).and_then(|dir| {
        let mut names: Vec<String> = fs::read_dir(dir).ok()?.flatten().take(2_000).filter(|e| !is_protected_windows_path(&e.path())).map(|e| e.file_name().to_string_lossy().to_string() + if e.path().is_dir() { "/" } else { "" }).collect();
        names.sort();
        let more = names.len().saturating_sub(SHOWN);
        names.truncate(SHOWN);
        (!names.is_empty()).then(|| format!(". {} içinde olanlar: {}{}", shown(dir), names.join(", "), if more > 0 { format!(" ve {more} tane daha") } else { String::new() }))
    });
    listing.unwrap_or_default() + ". Adı tahmin etme, find_files ile ara."
}

fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut corner = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let next = (corner + usize::from(ca != *cb)).min(row[j] + 1).min(row[j + 1] + 1);
            corner = row[j + 1];
            row[j + 1] = next;
        }
    }
    row[b.len()]
}

#[cfg(test)]
mod read_and_edit_tests {
    use super::*;

    #[test]
    fn a_range_of_a_huge_file_can_be_read() {
        let (state, root) = super::super::tests::make_test_state("dev_dosya");
        let file = root.join("dev.log");
        let mut text: String = (1..=1_100_000).map(|i| format!("kayıt {i} çğ\r\n")).collect();
        text.push_str("son satır");
        fs::write(&file, &text).unwrap();
        assert!(text.len() > 16 * 1024 * 1024);
        let read = |args: Value| {
            let mut args = args;
            args["path"] = json!(file.to_string_lossy());
            try_exec_fs_tool(&state, "read_file", &args).unwrap()
        };
        assert_eq!(read(json!({"start_line": 900_000, "end_line": 900_001})), "[Satır 900000..900001 / Toplam 1100001]\n900000: kayıt 900000 çğ\n900001: kayıt 900001 çğ\n");
        assert_eq!(read(json!({"start_line": 1_100_001})), "[Satır 1100001..1100001 / Toplam 1100001]\n1100001: son satır\n");
        let whole = read(json!({}));
        assert!(whole.starts_with("[Satır 1..") && whole.contains("start_line=") && whole.chars().count() < 65_000);
        let next: usize = whole.rsplit_once("start_line=").unwrap().1.split(' ').next().unwrap().parse().unwrap();
        assert!(whole.contains(&format!("\n{}: ", next - 1)) && !whole.contains(&format!("\n{next}: ")));
        assert!(read(json!({"start_line": 5_000_000})).contains("dosya sonunu aşıyor"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_huge_single_line_is_not_read_into_memory() {
        let (state, root) = super::super::tests::make_test_state("dev_satir");
        let file = root.join("tek.json");
        {
            use std::io::Write;
            let mut f = fs::File::create(&file).unwrap();
            f.write_all("ilk\na".as_bytes()).unwrap();
            // Tek sayıda baytla başlar: sınır bir harfin ortasına denk gelir.
            let chunk = "ğ".repeat(1 << 19);
            for _ in 0..300 {
                f.write_all(chunk.as_bytes()).unwrap();
            }
            f.write_all("\nson".as_bytes()).unwrap();
        }
        let read = |args: Value| {
            let mut args = args;
            args["path"] = json!(file.to_string_lossy());
            try_exec_fs_tool(&state, "read_file", &args).unwrap()
        };
        let out = read(json!({ "start_line": 2, "end_line": 2 }));
        assert!(out.starts_with("[Satır 2..2 / Toplam 3]\n2: ağğğ") && out.contains("2. satır 307200 KB, yalnız başı"), "{}", out.chars().take(300).collect::<String>());
        assert!(!out.contains('\u{FFFD}') && !out.contains('Ä') && out.chars().count() < 65_000);
        assert_eq!(read(json!({ "start_line": 3 })), "[Satır 3..3 / Toplam 3]\n3: son\n");
        let all = read(json!({}));
        assert!(all.starts_with("[Satır 1..1 / Toplam 3]\n1: ilk") && all.contains("start_line=2"), "{}", all.chars().take(300).collect::<String>());
        let _ = fs::remove_dir_all(root);

        use std::io::Read;
        let mut endless = std::io::BufReader::new(std::io::repeat(b'a').take(300 << 20));
        let mut line = Vec::new();
        assert_eq!(read_line_start(&mut endless, 1_000, &mut line), Some((300 << 20) - 1_000));
        assert!(line.capacity() < 1 << 20, "{} bayt ayrıldı", line.capacity());
    }

    #[test]
    fn an_undecodable_line_of_a_big_log_is_not_shown_empty() {
        let (state, root) = super::super::tests::make_test_state("bozuk_satir");
        let file = root.join("g.log");
        let mut bytes = "düzgün satır\n".repeat(1_300_000).into_bytes();
        bytes.extend_from_slice(b"HATA\0 kritik kayit\nson\n");
        fs::write(&file, &bytes).unwrap();
        let out = try_exec_fs_tool(&state, "read_file", &json!({ "path": file, "start_line": 1_300_001, "end_line": 1_300_001 })).unwrap();
        assert!(out.contains("kritik kayit"), "{out}");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_wrong_name_gets_the_right_one() {
        let (state, root) = super::super::tests::make_test_state("yanlis_ad");
        fs::create_dir_all(root.join("src").join("derin")).unwrap();
        for f in ["src/tools_fs.rs", "src/derin/ayarlar.toml", "src/auth.json"] {
            fs::write(root.join(f), "x").unwrap();
        }
        let read = |p: &str| try_exec_fs_tool(&state, "read_file", &json!({ "path": root.join(p) })).unwrap();
        assert!(read("src/tool_fs.rs").contains("tools_fs.rs"), "{}", read("src/tool_fs.rs"));
        assert!(read("src/tools_fs.ts").contains("tools_fs.rs"));
        assert!(!read("src/auth.jsn").contains("auth.json"), "sır dosyasının adı önerilmez");
        assert!(read("src/bambaska_bir_ad.txt").contains("find_files"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn an_edit_reports_only_what_changed() {
        let (state, root) = super::super::tests::make_test_state("kisa_fark");
        let file = root.join("a.rs");
        let old: String = (0..60).map(|i| format!("    let x{i} = {i};\n")).collect();
        fs::write(&file, format!("fn a() {{\n{old}}}\n")).unwrap();
        let edit = |args: Value| {
            let mut args = args;
            args["path"] = json!(file.to_string_lossy());
            try_exec_fs_tool(&state, "edit_file", &args).unwrap()
        };
        let out = edit(json!({ "old_text": old, "new_text": old.replace("x7 ", "yedi ") }));
        assert!(out.contains("@@ -8,3 +8,3 @@ Satır 8\n      let x6 = 6;\n-     let x7 = 7;\n+     let yedi = 7;\n      let x8 = 8;\n```"), "{out}");
        assert!(out.chars().count() < 400, "{out}");
        let part = edit(json!({ "old_text": "= 59", "new_text": "= 60" }));
        assert!(part.contains("-     let x59 = 59;\n+     let x59 = 60;"), "satır içi düzenlemede bütün satır görünür: {part}");
        let many = edit(json!({ "old_text": "let ", "new_text": "const ", "replace_all": true }));
        assert!(many.contains("60 değişiklik") && many.matches("@@ -").count() == 3, "{many}");
        let _ = fs::remove_dir_all(root);
    }
}

#[cfg(test)]
mod security_tests {
    use super::is_protected_windows_path;
    use std::path::Path;

    #[test]
    fn a_call_missing_its_text_leaves_the_file_untouched() {
        use super::try_exec_fs_tool;
        use serde_json::json;
        let (state, root) = super::super::tests::make_test_state("fs_missing_text");
        let file = root.join("dolu.txt");
        std::fs::write(&file, "önemli metin").unwrap();
        let path = file.to_string_lossy().to_string();
        for (tool, args) in [("write_file", json!({"path": path})), ("edit_file", json!({"path": path, "old_text": "önemli"}))] {
            let out = try_exec_fs_tool(&state, tool, &args).unwrap();
            assert!(out.starts_with("Hata:"), "{tool}: {out}");
            assert_eq!(std::fs::read_to_string(&file).unwrap(), "önemli metin", "{tool}");
        }
        try_exec_fs_tool(&state, "write_file", &json!({"path": path, "content": ""})).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "", "açıkça boş metin yazılabilir");
        let _ = std::fs::remove_dir_all(root);
    }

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
        assert!(is_protected_windows_path(Path::new(r"C:\proj\.env")));
        assert!(is_protected_windows_path(Path::new(r"C:\proj\.env.production")));
        assert!(is_protected_windows_path(Path::new(r"C:\proj\server.pem")));
        assert!(is_protected_windows_path(Path::new(r"C:\proj\private.key")));
        assert!(is_protected_windows_path(Path::new(r"C:\proj\minus-memory.db")));
        assert!(is_protected_windows_path(Path::new(r"C:\proj\CON")));
        assert!(is_protected_windows_path(Path::new(r"C:\proj\NUL.txt")));
        assert!(is_protected_windows_path(Path::new(r"C:\proj\COM1")));
        assert!(is_protected_windows_path(Path::new("/etc/shadow")));
        assert!(!is_protected_windows_path(Path::new(r"C:\Users\serve\Minus\README.md")));
    }

    #[test]
    fn edit_file_matcher_handles_crlf_lf_whitespace_and_diagnostics() {
        // 1. CRLF dosya + LF old_text (Windows'ta en sık hata sebebi)
        let crlf_doc = "fn alpha() {\r\n    let x = 1;\r\n    println!(\"{x}\");\r\n}\r\n";
        let (spans, mode) = super::find_edit_spans(crlf_doc, "    let x = 1;\n    println!(\"{x}\");");
        assert_eq!(mode, super::EditMatchMode::NormalizedEol);
        assert_eq!(spans.len(), 1);
        assert_eq!(&crlf_doc[spans[0].0..spans[0].1], "    let x = 1;\r\n    println!(\"{x}\");");

        // 2. Girinti / satır sonu boşluğu farkı (LineTrimmed fallback)
        let (spans_ws, mode_ws) = super::find_edit_spans(crlf_doc, "  let x = 1;  \n  println!(\"{x}\");");
        assert_eq!(mode_ws, super::EditMatchMode::LineTrimmed);
        assert_eq!(spans_ws.len(), 1);

        // 3. Dosya sonu EOL koruması
        assert_eq!(super::normalize_eol_for_file("a\nb\n", true), "a\r\nb\r\n");
        assert_eq!(super::normalize_eol_for_file("a\r\nb\r\n", false), "a\nb\n");

        // 4. Satır numarası kopyalama uyarısı ve en yakın satır ipucu
        let diag = super::build_edit_not_found_diagnostic(
            crlf_doc,
            "2: let x = 999;",
            Path::new("demo.rs"),
        );
        assert!(diag.contains("satır numarası"));
        let diag2 = super::build_edit_not_found_diagnostic(
            crlf_doc,
            "fn alpha() {\n    let x = 999;\n}",
            Path::new("demo.rs"),
        );
        assert!(diag2.contains("fn alpha()"));
    }

    #[test]
    fn decode_text_bytes_handles_utf8_utf16le_utf16be_and_rejects_binary() {
        // 1. UTF-8 with BOM
        let utf8_bom = b"\xEF\xBB\xBFhello world\n";
        assert_eq!(super::decode_text_bytes(utf8_bom).as_deref(), Some("hello world\n"));

        // 2. UTF-16 LE with BOM (PowerShell 5.1 '>' / Out-File çıktısı)
        let mut utf16_le = vec![0xFFu8, 0xFEu8];
        for u in "warning: test\r\n".encode_utf16() {
            utf16_le.extend_from_slice(&u.to_le_bytes());
        }
        assert_eq!(super::decode_text_bytes(&utf16_le).as_deref(), Some("warning: test\r\n"));

        // 3. UTF-16 BE with BOM
        let mut utf16_be = vec![0xFEu8, 0xFFu8];
        for u in "error: fail\n".encode_utf16() {
            utf16_be.extend_from_slice(&u.to_be_bytes());
        }
        assert_eq!(super::decode_text_bytes(&utf16_be).as_deref(), Some("error: fail\n"));

        // 4. Non-UTF-8 ANSI / Windows-1254 text (no NUL bytes) -> lossy decode, never crashes
        let ansi = b"test \xFD\xFE ok\n";
        assert!(super::decode_text_bytes(ansi).unwrap().contains("test"));

        // 5. Genuine binary (NUL bytes without UTF-16 structure) -> None
        let bin = b"\x7FELF\x00\x00\x00\x01\x02\x00\x00\x00";
        assert!(super::decode_text_bytes(bin).is_none());
    }
}

fn decode_text_bytes(bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() {
        return Some(String::new());
    }
    // 1. UTF-16 LE BOM (PowerShell 5.1 '>' / Out-File varsayılanı)
    if bytes.starts_with(&[0xFF, 0xFE]) && bytes.len() >= 2 {
        let rest = &bytes[2..];
        let units: Vec<u16> = rest
            .as_chunks::<2>().0.iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return Some(String::from_utf16_lossy(&units));
    }
    // 2. UTF-16 BE BOM
    if bytes.starts_with(&[0xFE, 0xFF]) && bytes.len() >= 2 {
        let rest = &bytes[2..];
        let units: Vec<u16> = rest
            .as_chunks::<2>().0.iter()
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        return Some(String::from_utf16_lossy(&units));
    }
    // 3. UTF-8 (isteğe bağlı UTF-8 BOM temizlenir)
    if let Ok(s) = std::str::from_utf8(bytes) {
        if s.contains('\0') {
            return None;
        }
        return Some(s.strip_prefix('\u{FEFF}').unwrap_or(s).to_string());
    }
    // 4. BOM'suz UTF-16 LE sezgisi (çift uzunluk, tek indekslerde yoğun 0x00, çift indekslerde neredeyse hiç 0x00 yok)
    if bytes.len() >= 8 && bytes.len().is_multiple_of(2) {
        let sample_pairs = (bytes.len() / 2).min(256);
        let mut odd_nul = 0usize;
        let mut even_nul = 0usize;
        for i in 0..sample_pairs {
            if bytes[2 * i] == 0 {
                even_nul += 1;
            }
            if bytes[2 * i + 1] == 0 {
                odd_nul += 1;
            }
        }
        if odd_nul * 10 >= sample_pairs * 4 && even_nul * 20 <= sample_pairs {
            let units: Vec<u16> = bytes
                .as_chunks::<2>().0.iter()
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            return Some(String::from_utf16_lossy(&units));
        }
    }
    // 5. NUL baytı içermiyorsa Windows-1254 / Latin-1 metin -> Türkçe ANSI kod sayfasıyla oku
    if !bytes.contains(&0) {
        return Some(encoding_rs::WINDOWS_1254.decode_without_bom_handling(bytes).0.into_owned());
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EditMatchMode {
    Exact,
    NormalizedEol,
    LineTrimmed,
}

fn normalize_eol_for_file(text: &str, use_crlf: bool) -> String {
    let lf = text.replace("\r\n", "\n");
    if use_crlf {
        lf.replace('\n', "\r\n")
    } else {
        lf
    }
}

/// Süren sohbet turunun adı; tur yoksa boş.
fn turn_id(state: &AppState, sid: Option<&str>) -> String {
    sid.and_then(|sid| {
        let job = state.active_streams.lock().unwrap_or_else(|e| e.into_inner()).get(sid).cloned()?;
        let start = job.inner.lock().unwrap_or_else(|e| e.into_inner()).start_ts;
        Some(format!("{sid}:{start}"))
    })
    .unwrap_or_default()
}

/// Kabuk komutunu çalıştırır; değiştirdiği ve sildiği metin dosyaları geri alınabilir olur, bütün değişiklikler sonuca yazılır.
pub(super) fn with_shell_history(state: &AppState, sid: Option<&str>, cwd: &Path, run: impl FnOnce() -> ToolExecResult) -> ToolExecResult {
    static WATCH: std::sync::LazyLock<minus_tools::shell_watch::ShellWatch> = std::sync::LazyLock::new(Default::default);
    let Ok(root) = fs::canonicalize(cwd) else { return run() };
    let before = WATCH.before(&root, protected_path_filter());
    let mut result = run();
    let (_, changes) = before.after(&root, &turn_id(state, sid), crate::v4::system::global_file_history(), protected_path_filter());
    result.file_changes = file_changes::shell_changes(changes, &root, cwd);
    result
}

/// Dosyayı geçmişe kaydederek yazar. Aynı sohbet turundaki düzenlemeler birlikte geri alınabilir.
fn write_with_history(state: &AppState, sid: Option<&str>, path: &Path, content: &[u8]) -> std::io::Result<()> {
    let history = crate::v4::system::global_file_history();
    let turn = turn_id(state, sid);
    let taken = history.snapshot_before_turn_edit(path, &turn).unwrap_or_else(|e| {
        eprintln!("[tools_fs] dosya geçmişi kaydedilemedi ({}): {e}", shown(path));
        false
    });
    let written = write_atomic(path, content);
    if taken {
        match written {
            Ok(()) => history.record_written(path, content),
            Err(_) => history.discard_last(path),
        }
    }
    written
}

/// Var olan dosyanın UTF-8 işaretini (BOM) ve UTF-16 kodlamasını korur: PowerShell 5 ve Excel işaretsiz UTF-8'deki
/// Türkçe harfleri bozuk okur.
fn encode_like_existing(path: &Path, content: &str) -> Vec<u8> {
    use std::io::Read;
    let mut head = Vec::new();
    let _ = fs::File::open(path).and_then(|f| f.take(3).read_to_end(&mut head));
    if head.starts_with(&[0xFF, 0xFE]) {
        return TextEncoding::Utf16Le.encode(content.trim_start_matches('\u{feff}')).unwrap_or_default();
    }
    let bom = if head == [0xEF, 0xBB, 0xBF] && !content.starts_with('\u{feff}') { "\u{feff}" } else { "" };
    [bom.as_bytes(), content.as_bytes()].concat()
}

/// Girintisi dosyadakinden farklı yazılmış düzenlemeyi dosyanın girintisine uydurur: değişmeyen satırlar dosyadaki
/// hâliyle kalır, yeniler ilk satırdaki fark kadar kaydırılır.
fn fit_indentation(matched: &str, old_text: &str, new_text: &str) -> String {
    let indent = |line: &str| line[..line.len() - line.trim_start().len()].to_string();
    let pairs: Vec<(&str, &str)> = old_text.lines().zip(matched.lines()).filter(|(old, _)| !old.trim().is_empty()).collect();
    let Some((old_indent, file_indent)) = pairs.first().map(|(old, file)| (indent(old), indent(file))) else {
        return new_text.to_string();
    };
    let fit = |line: &str| {
        let text = line.trim_end_matches(['\r', '\n']);
        let eol = &line[text.len()..];
        if text.trim().is_empty() {
            return line.to_string();
        }
        if let Some((_, kept)) = pairs.iter().find(|(old, _)| old.trim_end() == text.trim_end()) {
            return format!("{kept}{eol}");
        }
        let own = indent(text);
        let fitted = match own.strip_prefix(&old_indent) {
            Some(deeper) => format!("{file_indent}{deeper}"),
            None => file_indent.chars().take(file_indent.chars().count().saturating_sub(old_indent.len() - own.len())).collect(),
        };
        format!("{fitted}{}{eol}", text.trim_start())
    };
    new_text.split_inclusive('\n').map(fit).collect()
}

/// Düzenlenen dosyanın kodlaması; kaydederken aynen korunur.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum TextEncoding {
    Utf8,
    Utf16Le,
    Windows1254,
}

impl TextEncoding {
    pub(super) fn decode(bytes: &[u8]) -> Option<(String, Self)> {
        if let Ok(s) = std::str::from_utf8(bytes) {
            return (!bytes.contains(&0)).then(|| (s.to_string(), Self::Utf8));
        }
        if let Some(body) = bytes.strip_prefix(&[0xFF, 0xFE]) {
            let (text, had_errors) = encoding_rs::UTF_16LE.decode_without_bom_handling(body);
            return (!had_errors).then(|| (text.into_owned(), Self::Utf16Le));
        }
        if bytes.contains(&0) || bytes.starts_with(&[0xFE, 0xFF]) {
            return None;
        }
        let (text, _) = encoding_rs::WINDOWS_1254.decode_without_bom_handling(bytes);
        Some((text.into_owned(), Self::Windows1254))
    }

    fn encode(self, text: &str) -> Option<Vec<u8>> {
        match self {
            Self::Utf8 => Some(text.as_bytes().to_vec()),
            Self::Utf16Le => {
                let mut out = vec![0xFF, 0xFE];
                text.encode_utf16().for_each(|u| out.extend(u.to_le_bytes()));
                Some(out)
            }
            Self::Windows1254 => {
                let (bytes, _, unmappable) = encoding_rs::WINDOWS_1254.encode(text);
                (!unmappable).then(|| bytes.into_owned())
            }
        }
    }
}

/// Dolu satırların tümü `12: ` biçiminde numaralıysa numaraları atar.
fn strip_line_numbers(text: &str) -> Option<String> {
    let mut out = Vec::new();
    let mut any = false;
    for line in text.split('\n') {
        if line.trim().is_empty() {
            out.push(line);
            continue;
        }
        let (no, rest) = line.split_once(':')?;
        if no.is_empty() || !no.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        any = true;
        out.push(rest.strip_prefix(' ').unwrap_or(rest));
    }
    any.then(|| out.join("\n"))
}

/// `new_text` içinden satır numaralarını atar. Yalnızca bir kısmı numaralıysa, `old_text`in numaralarını sürdürenler
/// atılır; öteki satırlar olduğu gibi kalır.
fn strip_numbers_near(new_text: &str, old_text: &str) -> String {
    if let Some(clean) = strip_line_numbers(new_text) {
        return clean;
    }
    let number = |line: &str| line.split_once(':').and_then(|(no, rest)| Some((no.parse::<usize>().ok()?, rest.strip_prefix(' ').unwrap_or(rest).to_string())));
    let first = old_text.lines().find_map(number).map_or(0, |(no, _)| no);
    let range = first..first + old_text.lines().count() + new_text.lines().count();
    let clean = |line: &str| number(line).filter(|(no, _)| range.contains(no)).map_or_else(|| line.to_string(), |(_, rest)| rest);
    new_text.split('\n').map(clean).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod shell_history_tests {
    use super::*;

    #[test]
    fn what_a_command_changed_can_be_undone() {
        let (state, root) = super::super::tests::make_test_state("kabuk_gecmis");
        let file = root.join("ayar.txt");
        fs::write(&file, "ilk hâl").unwrap();
        let out = with_shell_history(&state, None, &root, || {
            fs::write(&file, "komut yazdı").unwrap();
            ToolExecResult::success("tamam".into(), 1)
        });
        assert_eq!(out.combined, "tamam");
        assert!(crate::v4::system::global_file_history().undo_last_turn(&file).unwrap());
        assert_eq!(fs::read_to_string(&file).unwrap(), "ilk hâl");
        let _ = fs::remove_dir_all(root);
    }
}

#[cfg(test)]
mod edit_encoding_tests {
    use super::*;

    #[test]
    fn encodings_round_trip_and_line_numbers_are_stripped() {
        for enc in [TextEncoding::Utf16Le, TextEncoding::Windows1254, TextEncoding::Utf8] {
            let raw = enc.encode("ığüşöçİ\r\nx").unwrap();
            let (text, got) = TextEncoding::decode(&raw).unwrap();
            assert_eq!((text.as_str(), got), ("ığüşöçİ\r\nx", enc));
        }
        assert!(TextEncoding::Windows1254.encode("漢").is_none());
        assert!(TextEncoding::decode(&[1, 0, 200, 0]).is_none());
        assert_eq!(strip_line_numbers("12: let a;\n13:   b").as_deref(), Some("let a;\n  b"));
        assert!(strip_line_numbers("12: a\nfn x() {}").is_none());
    }
}

fn find_edit_spans(existing: &str, old_text: &str) -> (Vec<(usize, usize)>, EditMatchMode) {
    // 1. Birebir bayt eşleşmesi
    let exact: Vec<(usize, usize)> = existing
        .match_indices(old_text)
        .map(|(s, m)| (s, s + m.len()))
        .collect();
    if !exact.is_empty() {
        return (exact, EditMatchMode::Exact);
    }

    // 2. CRLF <-> LF normalize eşleşmesi (orijinal bayt ofset haritasıyla)
    let norm_old = old_text.replace("\r\n", "\n");
    let mut norm_existing = String::with_capacity(existing.len());
    let mut norm_to_orig: Vec<usize> = Vec::with_capacity(existing.len() + 1);
    let bytes = existing.as_bytes();
    let mut idx = 0usize;
    while idx < bytes.len() {
        if bytes[idx] == b'\r' && idx + 1 < bytes.len() && bytes[idx + 1] == b'\n' {
            norm_existing.push('\n');
            norm_to_orig.push(idx);
            idx += 2;
        } else {
            let Some(ch) = existing[idx..].chars().next() else { break };
            let clen = ch.len_utf8();
            norm_existing.push(ch);
            for b in 0..clen {
                norm_to_orig.push(idx + b);
            }
            idx += clen;
        }
    }
    norm_to_orig.push(existing.len());

    let eol_matches: Vec<(usize, usize)> = norm_existing
        .match_indices(&norm_old)
        .map(|(ns, m)| (norm_to_orig[ns], norm_to_orig[ns + m.len()]))
        .collect();
    if !eol_matches.is_empty() {
        return (eol_matches, EditMatchMode::NormalizedEol);
    }

    // 3. Satır bazlı kırpılmış (girinti / satır sonu boşluğu toleranslı) eşleşme
    let trailing_nl = norm_old.ends_with('\n');
    let mut old_lines: Vec<&str> = norm_old.split('\n').collect();
    if trailing_nl {
        old_lines.pop();
    }
    if old_lines.is_empty() || !old_lines.iter().any(|l| !l.trim().is_empty()) {
        return (Vec::new(), EditMatchMode::Exact);
    }

    struct LineSpan<'a> {
        start: usize,
        end_no_eol: usize,
        end_with_eol: usize,
        text: &'a str,
    }
    let mut ex_lines: Vec<LineSpan<'_>> = Vec::new();
    let mut pos = 0usize;
    while pos < existing.len() {
        let rest = &existing[pos..];
        if let Some(nl_rel) = rest.find('\n') {
            let end_with_eol = pos + nl_rel + 1;
            let end_no_eol = if nl_rel > 0 && rest.as_bytes()[nl_rel - 1] == b'\r' {
                pos + nl_rel - 1
            } else {
                pos + nl_rel
            };
            ex_lines.push(LineSpan {
                start: pos,
                end_no_eol,
                end_with_eol,
                text: &existing[pos..end_no_eol],
            });
            pos = end_with_eol;
        } else {
            let end = existing.len();
            let end_no_eol = if rest.ends_with('\r') { end - 1 } else { end };
            ex_lines.push(LineSpan {
                start: pos,
                end_no_eol,
                end_with_eol: end,
                text: &existing[pos..end_no_eol],
            });
            break;
        }
    }

    let win = old_lines.len();
    if ex_lines.len() >= win {
        let mut trimmed_spans: Vec<(usize, usize)> = Vec::new();
        let mut i = 0usize;
        while i + win <= ex_lines.len() {
            let all_match = (0..win).all(|k| ex_lines[i + k].text.trim() == old_lines[k].trim());
            if all_match {
                let s = ex_lines[i].start;
                let e = if trailing_nl {
                    ex_lines[i + win - 1].end_with_eol
                } else {
                    ex_lines[i + win - 1].end_no_eol
                };
                trimmed_spans.push((s, e));
                i += win;
            } else {
                i += 1;
            }
        }
        if !trimmed_spans.is_empty() {
            return (trimmed_spans, EditMatchMode::LineTrimmed);
        }
    }

    (Vec::new(), EditMatchMode::Exact)
}

fn build_edit_not_found_diagnostic(existing: &str, old_text: &str, abs: &Path) -> String {
    let mut msg = format!("Hata: old_text dosyada bulunamadı ({}).", shown(abs));

    // read_file satır numarası öneki (ör. "123: kod" veya "123 | kod") yapıştırılmış mı?
    let has_line_prefix = old_text.lines().any(|l| {
        let t = l.trim_start();
        let digits = t.bytes().take_while(|b| b.is_ascii_digit()).count();
        if digits == 0 {
            return false;
        }
        let after = &t[digits..];
        after.starts_with(": ") || after.starts_with(" | ") || after.starts_with('|')
    });
    if has_line_prefix {
        msg.push_str(
            "\n[İPUCU] old_text içine satır numarası (ör. '123:') ekleme; yalnızca ham dosya metnini yaz.",
        );
    }

    // En ayırt edici eşleşen satırı bulup dosyadaki gerçek satırları göster
    let mut candidates: Vec<&str> = old_text
        .lines()
        .map(str::trim)
        .filter(|l| l.len() >= 4)
        .collect();
    candidates.sort_by_key(|c| std::cmp::Reverse(c.len()));
    let all_lines: Vec<&str> = existing.lines().collect();
    let hit_idx = candidates.iter().find_map(|needle| {
        let needle_low = needle.to_ascii_lowercase();
        all_lines
            .iter()
            .position(|l| l.to_ascii_lowercase().contains(&needle_low))
    });
    if let Some(hit_idx) = hit_idx {
        let from = hit_idx.saturating_sub(2);
        let to = (hit_idx + 3).min(all_lines.len());
        msg.push_str("\n[YAKIN EŞLEŞME — dosyadaki güncel satırlar]:");
        for (i, line) in all_lines[from..to].iter().enumerate() {
            msg.push_str(&format!("\n{}: {}", from + i + 1, line));
        }
    }
    msg.push_str("\nÖnce read_file ile güncel satırları okuyup old_text'i birebir eşleştir.");
    msg
}

/// `read_file` ve `search_files` için PDF (sayfa numaralı) ve Word metni. Uzun belge sayfa sayfa okunurken
/// ya da art arda aranırken yeniden çözülmesin diye son belgelerin metni bellekte kalır.
fn document_text(abs: &Path) -> Result<Arc<str>, String> {
    type Known = (PathBuf, u64, Option<std::time::SystemTime>, Arc<str>);
    static RECENT: std::sync::Mutex<Vec<Known>> = std::sync::Mutex::new(Vec::new());
    const KEPT_DOCUMENTS: usize = 40;
    const KEPT_BYTES: usize = 32 * 1024 * 1024;
    let meta = fs::metadata(abs).map_err(|e| format!("Okuma hatası ({}): {e}", shown(abs)))?;
    let (size, changed) = (meta.len(), meta.modified().ok());
    let recent = || RECENT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((.., text)) = recent().iter().find(|(p, s, t, _)| p == abs && *s == size && *t == changed) {
        return Ok(text.clone());
    }
    let word = abs.extension().is_some_and(|e| e.eq_ignore_ascii_case("docx"));
    let text: Arc<str> = if word { minus_rag::extract_docx_text(abs) } else { minus_rag::extract_pdf_pages(abs) }.map_err(|e| format!("Hata: {e}"))?.into();
    let mut kept = recent();
    kept.retain(|(p, ..)| p != abs);
    kept.push((abs.to_path_buf(), size, changed, text.clone()));
    while kept.len() > KEPT_DOCUMENTS || (kept.len() > 1 && kept.iter().map(|(.., t)| t.len()).sum::<usize>() > KEPT_BYTES) {
        kept.remove(0);
    }
    Ok(text)
}

fn is_document(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf") || e.eq_ignore_ascii_case("docx"))
}

fn read_pdf_text_with_slice(abs: &Path, start_opt: Option<usize>, end_opt: Option<usize>) -> String {
    const MAX_PDF_BYTES: u64 = 64 * 1024 * 1024;
    if let Ok(meta) = fs::metadata(abs)
        && meta.len() > MAX_PDF_BYTES
    {
        return format!(
            "Hata: Belge çok büyük ({:.1} MB > 64 MB sınırı): {}",
            (meta.len() as f64) / (1024.0 * 1024.0),
            shown(abs)
        );
    }
    let text = match document_text(abs) {
        Ok(t) => t,
        Err(e) => return e,
    };
    let all_lines: Vec<&str> = text.lines().collect();
    let total_lines = all_lines.len();
    if total_lines == 0 {
        return format!("[Belge — 0 satır metin çıkarıldı: {}]", shown(abs));
    }
    let req_s = start_opt.unwrap_or(1).max(1);
    let req_e = end_opt.unwrap_or(total_lines).max(req_s).min(total_lines);
    if req_s > total_lines {
        return format!("[PDF Satır {req_s}..{req_s} / Toplam {total_lines}]\n(istenen başlangıç satırı belgenin sonunu aşıyor)");
    }
    const MAX_READ_CHARS: usize = 64_000;
    let mut out = format!("[PDF Satır {req_s}..{req_e} / Toplam {total_lines}]\n");
    let mut out_chars = out.chars().count();
    let mut shown = 0usize;
    let mut truncated = false;
    for (idx, line) in all_lines[req_s - 1..req_e].iter().enumerate() {
        let formatted = format!("{}: {line}\n", req_s + idx);
        let f_chars = formatted.chars().count();
        if out_chars + f_chars > MAX_READ_CHARS {
            truncated = true;
            break;
        }
        out.push_str(&formatted);
        out_chars += f_chars;
        shown += 1;
    }
    if truncated {
        let next_line = req_s + shown;
        out.push_str(&format!(
            "\n[KESİLDİ: 64.000 karakter sınırı. Devamı için read_file ile start_line={next_line} kullanın.]"
        ));
    }
    out
}

fn protected_path_filter() -> minus_tools::search::PathFilter {
    // Aranan klasörün gerçek yolu `search_base` içinde çözülür, gezinme de bağlantıların içine girmez.
    std::sync::Arc::new(|p: &Path| is_protected_entry(p))
}

fn search_base(state: &AppState, sid: Option<&str>, args: &Value) -> Result<PathBuf, String> {
    let raw = args.get("path").and_then(|v| v.as_str()).unwrap_or("").trim();
    if raw.is_empty() {
        let ws = session_workspace(state, sid);
        fs::canonicalize(&ws).map_err(|_| {
            format!("Error: this chat's own folder is still empty ({}). To search elsewhere pass 'path' with an absolute folder.", ws.display())
        })
    } else {
        resolve_and_confine_fs_path(state, sid, raw, false)
    }
}

/// `search_files`: ripgrep motoruyla dosya içi arama (tek dosya, klasör ve PDF).
fn search_files_tool(state: &AppState, sid: Option<&str>, args: &Value) -> String {
    use minus_tools::search::{FileSearcher, GlobFilter, LineMatcher, MAX_SEARCHED_BYTES, SearchRequest, display_path, search_dir, search_text};
    let query = args.get("query").or_else(|| args.get("pattern")).and_then(|v| v.as_str()).unwrap_or("").trim();
    if query.is_empty() {
        return "Hata: query boş".to_string();
    }
    let workspace = session_workspace(state, sid);
    let regex_opt = args.get("regex").and_then(|v| v.as_bool());
    let matcher = match LineMatcher::compile(query, regex_opt) {
        Ok(m) => m,
        Err(e) => return format!("Hata: {e}"),
    };
    let base = match search_base(state, sid, args) {
        Ok(p) => p,
        Err(e) => return e,
    };
    if !base.exists() {
        return format!("Hata: Yol bulunamadı: {}. find_files ile doğru yolu bul.", shown(&base));
    }
    let context = args
        .get("context_lines")
        .or_else(|| args.get("context"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0)
        .min(10) as usize;
    let max_results = args.get("max_results").and_then(|v| v.as_u64()).unwrap_or(200).clamp(1, 2000) as usize;
    let ext = args
        .get("ext")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().trim_start_matches(['*', '.']).to_ascii_lowercase())
        .filter(|s| !s.is_empty());
    let glob = match args.get("glob").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()) {
        Some(g) => match GlobFilter::new(g) {
            Ok(g) => Some(g),
            Err(e) => return format!("Hata: {e}"),
        },
        None => None,
    };

    let run = |m: &LineMatcher| -> Result<(String, bool, usize), String> {
        if base.is_file() {
            let size = fs::metadata(&base).map_or(0, |meta| meta.len());
            let read_error = |e: std::io::Error| format!("Okuma hatası ({}): {e}", shown(&base));
            let (lines, n) = if is_document(&base) {
                search_text(m, &document_text(&base)?, context, max_results)
            } else if size > MAX_SEARCHED_BYTES {
                return Err(format!("Hata: Dosya aranamayacak kadar büyük ({} MB): {}", size >> 20, shown(&base)));
            } else if size > 64 * 1024 * 1024 {
                FileSearcher::new(context).search(m, &base, size, max_results).map_err(read_error)?
            } else {
                let text = decode_text_bytes(&fs::read(&base).map_err(read_error)?)
                    .ok_or_else(|| format!("Hata: İkili (binary) dosyada aranamaz: {}", shown(&base)))?;
                search_text(m, &text, context, max_results)
            };
            let mut out = String::new();
            if n > 0 {
                out = format!("{}\n{}\n", display_path(&base, &workspace), lines.join("\n"));
                if n >= max_results {
                    out.push_str(&format!("[Sınır: ilk {n} eşleşme gösterildi.]\n"));
                }
            }
            return Ok((out, false, 1));
        }
        if let Some(kind @ ("pdf" | "docx")) = ext.as_deref() {
            return Ok((search_documents_in_dir(&workspace, &base, kind, m, context, max_results), false, 0));
        }
        let r = search_dir(&SearchRequest {
            root: &base,
            workspace: &workspace,
            matcher: m,
            ext: ext.as_deref(),
            glob: glob.as_ref(),
            context,
            max_results,
            files_only: args.get("files_only").and_then(|v| v.as_bool()).unwrap_or(false),
            blocked: protected_path_filter(),
        });
        let mut text = r.text;
        if r.used_ignored {
            text.push_str("[Not: eşleşmeler .gitignore kapsamındaki dosyalarda bulundu.]\n");
        }
        if r.too_big > 0 && !text.is_empty() {
            text.push_str(&format!("[Not: {} dosya {} MB'tan büyük olduğu için aranmadı.]\n", r.too_big, MAX_SEARCHED_BYTES >> 20));
        }
        Ok((text, r.timed_out, r.scanned))
    };

    let mut res = run(&matcher);
    // grep alışkanlığıyla yazılmış `a\|b` hiç eşleşmezse `a|b` olarak bir kez daha dene.
    if matches!(&res, Ok((t, _, _)) if t.is_empty())
        && query.contains("\\|")
        && regex_opt != Some(false)
        && let Ok(alt) = LineMatcher::compile(&query.replace("\\|", "|"), Some(true))
    {
        res = run(&alt);
    }
    match res {
        Err(e) => e,
        Ok((t, true, scanned)) if t.is_empty() => format!(
            "Arama 15 sn sınırında durdu ({scanned} dosya tarandı), eşleşme bulunamadı: {query}. Daha dar path, ext veya glob ver."
        ),
        Ok((t, _, scanned)) if t.is_empty() => format!("Eşleşme bulunamadı: {query} ({scanned} dosya tarandı)"),
        Ok((mut t, timed_out, _)) => {
            if timed_out {
                t.push_str("[UYARI: 15 sn sınırına ulaşıldı; sonuçlar kısmi.]\n");
            }
            if let Some(hint) = code_hint(&t, query, &base, &workspace) {
                t.push_str(&hint);
            }
            t
        }
    }
}

/// Aranan şey bir kod adıysa tanımının tam satır aralığı, tek dosyadaki işlev listesiyse kısa yolu.
fn code_hint(found: &str, query: &str, base: &Path, workspace: &Path) -> Option<String> {
    const DEFINES: &[&str] = &["fn", "def", "class", "struct", "enum", "trait", "interface", "function", "func", "type", "record"];
    let words = |s: &str| s.split(|c: char| !c.is_alphanumeric() && c != '_').filter(|w| !w.is_empty()).map(String::from).collect::<Vec<_>>();
    let asked = words(query);
    if asked.len() != 1 || asked[0] != query {
        let lists_code = asked.iter().any(|w| DEFINES.contains(&w.as_str())) && base.is_file();
        return (lists_code && minus_tools::symbols::outline(base).is_ok())
            .then(|| "[Hint: file_outline (call_expert_tool) lists this file's functions and classes with their line ranges in one call.]\n".to_string());
    }
    let mut file: Option<&str> = None;
    let mut files: Vec<&str> = Vec::new();
    for line in found.lines() {
        match line.split_once(':').filter(|(n, _)| n.trim().parse::<u64>().is_ok()) {
            Some((_, text)) => {
                let defines = words(text).windows(2).any(|w| w[1] == query && DEFINES.contains(&w[0].as_str()));
                if let Some(f) = file.filter(|f| defines && !files.contains(f)) {
                    files.push(f);
                }
            }
            None => file = Some(line.trim()),
        }
    }
    let mut out = String::new();
    for name in files.into_iter().take(3) {
        let symbols = minus_tools::symbols::outline(&workspace.join(name)).unwrap_or_default();
        for s in symbols.iter().filter(|s| *s.name == *query) {
            out.push_str(&format!("[Definition: {name}:{}-{}  {}]\n", s.line, s.end_line, s.signature));
        }
    }
    (!out.is_empty()).then_some(out)
}

fn search_documents_in_dir(
    workspace: &Path,
    base: &Path,
    ext: &str,
    matcher: &minus_tools::search::LineMatcher,
    context: usize,
    max_results: usize,
) -> String {
    let listing =
        minus_tools::search::find_files(base, Path::new(""), &format!("*.{ext}"), 40, protected_path_filter()).unwrap_or_default();
    let mut out = String::new();
    let mut total = 0usize;
    let paths: Vec<PathBuf> = listing.lines().filter_map(|l| l.split_once('\t').map(|(p, _)| PathBuf::from(p))).collect();
    // Belgeler dörderli çözülür; metinleri `document_text` belleğinden okunur.
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..4.min(paths.len()) {
            scope.spawn(|| {
                while let Some(path) = paths.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                    let _ = document_text(path);
                }
            });
        }
    });
    let mut unread = Vec::new();
    for path in &paths {
        if total >= max_results {
            break;
        }
        let Ok(text) = document_text(path) else {
            unread.push(minus_tools::search::display_path(path, workspace));
            continue;
        };
        let (lines, n) = minus_tools::search::search_text(matcher, &text, context, max_results - total);
        if n > 0 {
            total += n;
            out.push_str(&format!(
                "{}\n{}\n",
                minus_tools::search::display_path(path, workspace),
                lines.join("\n")
            ));
        }
    }
    if !unread.is_empty() {
        out.push_str(&format!("[Not: {} belge okunamadı, içlerinde aranmadı: {}]\n", unread.len(), unread.join(", ")));
    }
    if let Some(limit) = listing.lines().find(|l| l.starts_with('[')) {
        out.push_str(&format!("{limit}\n"));
    }
    out
}

#[cfg(test)]
mod document_tests {
    use super::*;

    #[test]
    fn documents_are_read_and_searched_without_python() {
        let (state, dir) = crate::server::tests::make_test_state("belge_oku");
        let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../rag/testdata/rapor.pdf");
        fs::create_dir_all(dir.join("belgeler")).unwrap();
        let pdf = dir.join("belgeler").join("ığdır.pdf");
        fs::copy(sample, &pdf).unwrap();
        let run = |tool: &str, args: Value| execute_agent_tool(&state, tool, &args).combined;
        let read = run("read_file", json!({ "path": pdf }));
        assert!(read.contains("--- Sayfa 1 / ") && read.contains("İstanbul'daki ığdır ve şırnak"), "{read}");
        let found = run("search_files", json!({ "query": "Kazan", "path": dir.join("belgeler"), "ext": "pdf" }));
        assert!(found.contains("Kazan") && found.contains("ığdır.pdf"), "{found}");
        // Dosya değişince eski metin kalmaz.
        fs::write(&pdf, b"%PDF-1.7\nbozuk").unwrap();
        assert!(run("read_file", json!({ "path": pdf })).starts_with("Hata"));
        let word = dir.join("belgeler").join("a.docx");
        fs::write(&word, b"zip degil").unwrap();
        assert!(run("read_file", json!({ "path": word })).starts_with("Hata"));
        let _ = fs::remove_dir_all(&dir);
    }
}

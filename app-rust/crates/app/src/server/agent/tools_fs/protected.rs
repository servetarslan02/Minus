//! Korunan yollar ve dosya aracının erişim sınırı.

use super::*;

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
pub(super) fn is_protected_entry(check_path: &Path) -> bool {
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
    if has_device_name(stripped) {
        return true;
    }
    is_secret_file(&norm)
}

/// Herhangi bir parçası Windows'un ayrılmış aygıt adı olan yol.
fn has_device_name(stripped: &str) -> bool {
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
    false
}

/// Anahtar, kimlik ve oturum dosyaları.
fn is_secret_file(norm: &Path) -> bool {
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

pub(in super::super) fn sandbox_category_for_file(filename: &str) -> &'static str {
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

pub(in super::super) fn resolve_fs_tool_path(state: &AppState, sid: Option<&str>, p_str: &str, is_write: bool) -> PathBuf {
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
pub(in super::super) fn shown(p: &Path) -> String {
    minus_tools::search::display_path(p, Path::new(""))
}

pub(in super::super) fn resolve_and_confine_fs_path(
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

pub(super) fn protected_path_filter() -> minus_tools::search::PathFilter {
    // Aranan klasörün gerçek yolu `search_base` içinde çözülür, gezinme de bağlantıların içine girmez.
    std::sync::Arc::new(|p: &Path| is_protected_entry(p))
}

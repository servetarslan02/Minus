//! MCP çıktısının yazılabileceği yolları denetler.

use super::*;

pub(super) fn is_sensitive_mcp_output_path(path: &std::path::Path) -> bool {
    for comp in path.components() {
        if let std::path::Component::Normal(os) = comp {
            let s = os.to_string_lossy().to_ascii_lowercase();
            if matches!(
                s.as_str(),
                ".git" | "ajan-ayar" | ".env" | "minus-auth.json" | "web-session.db"
            ) {
                return true;
            }
        }
    }
    false
}

pub(super) fn nearest_existing_canonical(path: &std::path::Path) -> Option<std::path::PathBuf> {
    let mut cur = path;
    loop {
        if cur.exists() {
            return std::fs::canonicalize(cur).ok();
        }
        cur = cur.parent()?;
    }
}

pub(super) fn is_under_allowed_roots(path: &std::path::Path, root: &std::path::Path) -> bool {
    let allowed_roots: Vec<std::path::PathBuf> = [Some(root.to_path_buf()), Some(std::env::temp_dir())]
        .into_iter()
        .flatten()
        .map(|p| std::fs::canonicalize(&p).unwrap_or(p))
        .collect();
    let Some(canon_anc) = nearest_existing_canonical(path) else {
        return false;
    };
    allowed_roots.iter().any(|r| canon_anc.starts_with(r))
}

/// Bir sohbetin ürettiği dosyaların yeri: `calismalar/sohbetler/<sohbet>`. Sohbet dışından gelen çağrınınki geçicidir.
#[derive(Clone, Debug)]
pub(in super::super) struct FileHome {
    pub(super) root: PathBuf,
    pub(super) folder: PathBuf,
}

impl FileHome {
    pub(in super::super) fn new(root: &std::path::Path, chat: Option<&str>) -> Self {
        let folder = chat.and_then(|id| session_sandbox_dir(root, id)).unwrap_or_else(|| std::env::temp_dir().join("minus"));
        Self { root: root.to_path_buf(), folder }
    }

    pub(in super::super) fn media(&self) -> PathBuf {
        self.folder.join("medya")
    }

    /// Modelin göreli yazdığı yol sohbetin klasöründen, `calismalar/…` diye başlıyorsa Minus'un klasöründen sayılır.
    pub(super) fn place(&self, relative: &str) -> Option<PathBuf> {
        let from_root = std::path::Path::new(relative).components().next().is_some_and(|c| c.as_os_str().eq_ignore_ascii_case("calismalar"));
        let placed = minus_core::safe_resolve_under(if from_root { &self.root } else { &self.folder }, relative)?;
        Some(into_chat_folder(&self.root, &self.folder, &placed).unwrap_or(placed))
    }
}

/// `calismalar` içinde yalnızca sohbetlerin klasörleri durur: oraya yazılmak istenen dosya sohbetin kendi klasörüne konur.
pub(in super::super) fn into_chat_folder(root: &std::path::Path, folder: &std::path::Path, target: &std::path::Path) -> Option<PathBuf> {
    let strip = |base: &std::path::Path| {
        let mut rest = target.components();
        base.components().all(|b| rest.next().is_some_and(|t| t.as_os_str().eq_ignore_ascii_case(b.as_os_str()))).then(|| rest.as_path().to_path_buf())
    };
    let work = root.join("calismalar");
    let tail = strip(&work).filter(|t| t.components().next().is_some() && strip(&work.join("sohbetler")).is_none())?;
    Some(folder.join(tail))
}

pub(in super::super) fn resolve_safe_mcp_output_path(
    home: &FileHome,
    explicit_path: Option<&str>,
    default_file_name: String,
) -> Result<std::path::PathBuf, String> {
    let root = home.root.as_path();
    let out_path = if let Some(p) = explicit_path.map(str::trim).filter(|s| !s.is_empty()) {
        let candidate = std::path::PathBuf::from(p);
        if candidate
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return Err(format!("Güvenlik engeli: '..' içeren kayıt yoluna izin verilmez: {p}"));
        }
        let resolved = if candidate.is_absolute() {
            if !is_under_allowed_roots(&candidate, root) {
                return Err(format!(
                    "Güvenlik engeli: kayıt yolu yalnızca çalışma alanı veya geçici klasör içinde olabilir: {p}"
                ));
            }
            into_chat_folder(root, &home.folder, &candidate).unwrap_or(candidate)
        } else {
            let r = home.place(p)
                .ok_or_else(|| format!("Güvenlik engeli: geçersiz göreli kayıt yolu: {p}"))?;
            if !is_under_allowed_roots(&r, root) {
                return Err(format!("Güvenlik engeli: sembolik bağ çalışma alanı dışına çıkıyor: {p}"));
            }
            r
        };
        if is_protected_windows_path(&resolved) || is_sensitive_mcp_output_path(&resolved) {
            return Err("Güvenlik engeli: korumalı sistem veya sır dosyasına yazılamaz.".to_string());
        }
        if let Ok(meta) = std::fs::symlink_metadata(&resolved)
            && meta.file_type().is_symlink()
        {
            return Err("Güvenlik engeli: sembolik bağ (symlink) üzerine yazılamaz.".to_string());
        }
        resolved
    } else {
        home.media().join(default_file_name)
    };
    if let Some(parent) = out_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("Kayıt klasörü oluşturulamadı: {e}"))?;
    }
    Ok(out_path)
}

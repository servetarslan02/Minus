//! Dosya yolunu tek biçime getirir.

use super::*;

pub(super) fn resolve_normalized_path(path: &Path) -> PathBuf {
    use std::path::Component;
    // Bileşenleri kökten itibaren adım adım birleştir; mevcut her ara klasörü
    // `..` çözümlemesinden ÖNCE canonicalize ederek symlink/junction + `..` kaçışını engelle.
    let mut cur = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::Prefix(p) => cur.push(p.as_os_str()),
            Component::RootDir => cur.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if cur.exists()
                    && let Ok(canon) = fs::canonicalize(&cur)
                {
                    cur = canon;
                }
                if !cur.pop() {
                    cur.push(comp.as_os_str());
                }
            }
            Component::Normal(s) => {
                cur.push(s);
                if cur.exists()
                    && let Ok(canon) = fs::canonicalize(&cur)
                {
                    cur = canon;
                }
            }
        }
    }
    cur
}

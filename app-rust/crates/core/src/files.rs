//! Güvenli yol çözme ve bölünmez dosya yazma.

use std::{
    fs, io,
    io::Write,
    os::windows::{
        ffi::OsStringExt,
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};
use windows::Win32::{
    Foundation::HANDLE,
    Storage::FileSystem::{
        GetFinalPathNameByHandleW, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_NAME_NORMALIZED,
    },
};

/// Dosyayı ya bütünüyle yeni içerikle ya da hiç değiştirmeden bırakır. İçerik yan dosyaya yazılıp
/// diske indirildikten sonra yerine geçer. Eksik üst klasör oluşturulur.
pub fn write_atomic(path: &Path, content: &[u8]) -> io::Result<()> {
    static SEQ: AtomicU64 = AtomicU64::new(0);

    let name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "dosya adı yok"))?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_file_name(format!(
        ".{}.{}.{}.tmp",
        name.to_string_lossy(),
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let result = fs::File::create(&tmp)
        .and_then(|mut file| file.write_all(content))
        .and_then(|()| persist_file(&tmp, path));
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Hazırlanmış yan dosyayı diske indirip `path`in yerine geçirir. Virüs tarayıcı ve dizinleyici
/// kilitlerine karşı kısa aralıklarla yeniden dener; başaramazsa ikisi de olduğu gibi kalır.
pub fn persist_file(tmp: &Path, path: &Path) -> io::Result<()> {
    const ATTEMPTS: u64 = 6;
    fs::OpenOptions::new().write(true).open(tmp)?.sync_all()?;
    let mut attempt = 1;
    loop {
        match fs::rename(tmp, path) {
            Err(_) if attempt < ATTEMPTS => std::thread::sleep(Duration::from_millis(10 * attempt)),
            result => return result,
        }
        attempt += 1;
    }
}

fn is_windows_reserved_device_name(component: &str) -> bool {
    let trimmed = component.trim_end_matches(['.', ' ']);
    let stem = trimmed.split('.').next().unwrap_or(trimmed);
    let upper = stem.to_ascii_uppercase();
    let numbered = |prefix: &str| {
        upper.strip_prefix(prefix).is_some_and(|n| n.len() == 1 && matches!(n.as_bytes()[0], b'1'..=b'9'))
    };
    matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL") || numbered("COM") || numbered("LPT")
}

pub fn safe_resolve_under(base: &Path, rel: &str) -> Option<PathBuf> {
    if rel.trim().is_empty() || rel.contains('\0') {
        return None;
    }
    let p = Path::new(rel);
    if p.is_absolute() {
        return None;
    }
    let mut out = base.to_path_buf();
    let mut pushed_normal = false;
    for c in p.components() {
        match c {
            Component::Normal(s) => {
                let seg = s.to_string_lossy();
                if seg.contains(':') || is_windows_reserved_device_name(&seg) {
                    return None;
                }
                out.push(s);
                pushed_normal = true;
            }
            Component::CurDir => {}
            _ => return None,
        }
    }
    if !pushed_normal {
        return None;
    }

    // Symlink / NTFS junction kaçış kontrolü
    if base.exists() {
        let canon_base = fs::canonicalize(base).ok()?;
        if out.exists() {
            let canon_out = fs::canonicalize(&out).ok()?;
            if !canon_out.starts_with(&canon_base) {
                return None;
            }
        } else {
            // Hedef henüz yok ama kırık bir symlink ise reddet
            if let Ok(meta) = fs::symlink_metadata(&out)
                && meta.file_type().is_symlink()
            {
                return None;
            }
            // Mevcut en derin atayı canonicalize edip base içinde kaldığını doğrula
            let mut ancestor = out.parent();
            while let Some(anc) = ancestor {
                if anc.exists() {
                    let canon_anc = fs::canonicalize(anc).ok()?;
                    if !canon_anc.starts_with(&canon_base) {
                        return None;
                    }
                    break;
                }
                if anc == base {
                    break;
                }
                ancestor = anc.parent();
            }
        }
    } else {
        // `base` henüz diskte yoksa bile kırık symlink ise reddet ve en yakın mevcut atayı doğrula
        if let Ok(meta) = fs::symlink_metadata(base)
            && meta.file_type().is_symlink()
        {
            return None;
        }
        let mut cur = base.parent();
        while let Some(anc) = cur {
            if let Ok(meta) = fs::symlink_metadata(anc)
                && meta.file_type().is_symlink()
            {
                return None;
            }
            if anc.exists() {
                let _ = fs::canonicalize(anc).ok()?;
                break;
            }
            cur = anc.parent();
        }
    }
    Some(out)
}

fn final_path(file: &fs::File) -> io::Result<PathBuf> {
    let handle = HANDLE(file.as_raw_handle());
    let mut buf = vec![0u16; 512];
    loop {
        // SAFETY: tanıtıcı `file` yaşadıkça açıktır; tampon boyutu dilimden alınır.
        let len = unsafe { GetFinalPathNameByHandleW(handle, &mut buf, FILE_NAME_NORMALIZED) } as usize;
        match len {
            0 => return Err(io::Error::last_os_error()),
            n if n < buf.len() => return Ok(std::ffi::OsString::from_wide(&buf[..n]).into()),
            n => buf.resize(n + 1, 0),
        }
    }
}

/// `safe_resolve_under` ile çözülen dosyayı bağlantı izlemeden açar ve açılan dosyanın gerçekten
/// `base` altında olduğunu tanıtıcı üzerinden doğrular; denetim ile açma arasında yol değiştirilemez.
pub fn safe_open_under(base: &Path, rel: &str) -> io::Result<fs::File> {
    let denied = |why: &str| io::Error::new(io::ErrorKind::PermissionDenied, why);
    let path = safe_resolve_under(base, rel).ok_or_else(|| denied("Yol temel klasörün dışında"))?;
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(path)?;
    if file.metadata()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
        return Err(denied("Dosya bir bağlantı"));
    }
    if !final_path(&file)?.starts_with(fs::canonicalize(base)?) {
        return Err(denied("Açılan dosya temel klasörün dışında"));
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_resolve_under_blocks_traversal_and_absolute_paths() {
        let base = Path::new(r"C:\tmp\minus_base");
        assert!(safe_resolve_under(base, "../secret.txt").is_none());
        assert!(safe_resolve_under(base, "sub/../../secret.txt").is_none());
        assert!(safe_resolve_under(base, "/etc/passwd").is_none());
        assert!(safe_resolve_under(base, r"C:\Windows\System32").is_none());
        assert!(safe_resolve_under(base, "C:relative_drive.txt").is_none());
        let ok = safe_resolve_under(base, "notlar/plan.md").expect("geçerli yol kabul edilmeli");
        assert_eq!(ok, base.join("notlar").join("plan.md"));
        // P0-1 regresyon: boş, '.', NUL, NTFS ADS ':' ve ayrılmış Windows cihaz adları engellenmeli
        assert!(safe_resolve_under(base, "").is_none());
        assert!(safe_resolve_under(base, "   ").is_none());
        assert!(safe_resolve_under(base, ".").is_none());
        assert!(safe_resolve_under(base, "not.md:gizli").is_none());
        assert!(safe_resolve_under(base, "CON").is_none());
        assert!(safe_resolve_under(base, "sub/nul.txt").is_none());
        assert!(safe_resolve_under(base, "a\0b.txt").is_none());
    }

    #[test]
    fn safe_open_under_and_nonexistent_base_validation() {
        let dir = std::env::temp_dir().join(format!("minus_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("sub")).unwrap();
        fs::write(dir.join("sub").join("ok.txt"), "merhaba").unwrap();

        // Geçerli dosya safe_open_under ile açılabilmeli
        let mut f = safe_open_under(&dir, "sub/ok.txt").expect("geçerli dosya açılmalı");
        let mut content = String::new();
        std::io::Read::read_to_string(&mut f, &mut content).unwrap();
        assert_eq!(content, "merhaba");

        // Yıkıcı: path traversal, mutlak yol, ayrılmış cihaz adı reddedilmeli
        assert!(safe_open_under(&dir, "../outside.txt").is_err());
        assert!(safe_open_under(&dir, "CON").is_err());
        assert!(safe_open_under(&dir, "sub/missing.txt").is_err());

        // Mevcut olmayan base dizini altında en yakın ata doğrulaması ile geçerli yol çözülmeli,
        // traversal reddedilmeli
        let missing_base = dir.join("henuz_yok").join("ic_dizin");
        assert!(safe_resolve_under(&missing_base, "not.md").is_some());
        assert!(safe_resolve_under(&missing_base, "../kacis.md").is_none());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn write_atomic_replaces_whole_file_and_leaves_nothing_behind() {
        let dir = std::env::temp_dir().join(format!("minus-atomic-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let file = dir.join("alt").join("ayar.json");
        write_atomic(&file, b"uzun ilk icerik").unwrap();
        std::thread::scope(|s| {
            for i in 0..8u8 {
                let file = &file;
                s.spawn(move || write_atomic(file, &[b'a' + i; 4096]).unwrap());
            }
        });
        let got = fs::read(&file).unwrap();
        assert!(got.len() == 4096 && got.iter().all(|b| *b == got[0]));
        assert!(write_atomic(&dir.join("alt"), b"x").is_err(), "klasörün üzerine yazılmaz");
        let count = |p: &Path| fs::read_dir(p).unwrap().count();
        assert_eq!((count(&dir), count(&dir.join("alt"))), (1, 1));
        let _ = fs::remove_dir_all(&dir);
    }
}

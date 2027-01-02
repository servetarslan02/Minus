//! modeller.ini okuma, yazma ve motor yaşam döngüsü kilidi.

use super::*;

pub(super) static ENGINE_LIFECYCLE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub(in super::super) fn lock_engine_lifecycle() -> std::sync::MutexGuard<'static, ()> {
    ENGINE_LIFECYCLE_LOCK.locked()
}

/// `modeller.ini` metni; dosya yoksa boştur. Okunamayan dosya boş sayılmaz, yoksa sonraki kayıt bütün modelleri silerdi.
pub(super) fn read_ini(ini: &Path) -> Result<String, String> {
    let bytes = match fs::read(ini) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(String::new()),
        Err(e) => return Err(format!("modeller.ini okunamadı: {e}")),
    };
    Ok(String::from_utf8(bytes).unwrap_or_else(|e| {
        // Not Defteri'nin eski kayıtları: BOM'lu UTF-16 ya da Windows-1254.
        let bytes = e.into_bytes();
        let encoding = encoding_rs::Encoding::for_bom(&bytes).map_or(encoding_rs::WINDOWS_1254, |(encoding, _)| encoding);
        encoding.decode(&bytes).0.into_owned()
    }))
}

/// Önceki sürümü `modeller.ini.bak` olarak saklayıp yenisini yazar.
pub(super) fn replace_ini(ini: &Path, content: &[u8]) -> std::io::Result<()> {
    match fs::read(ini) {
        Ok(old) => write_atomic(&ini.with_extension("ini.bak"), &old)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    write_atomic(ini, content)
}

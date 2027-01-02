//! Beceri yazar, siler ve eski sürümleri saklar.

use minus_core::Locked as _;
use super::*;

pub(super) const MAX_VERSIONS: usize = 30;

pub(super) const DELETED_KEPT: Duration = Duration::from_secs(90 * 24 * 3600);

/// Kaydetme, silme ve geçmiş aynı anda ilerlemez; iki kayıt birbirinin önceki hâlini ya da sürümünü atlamaz.
pub(super) fn write_lock() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.locked()
}

pub(super) fn now_ms() -> u64 {
    minus_core::since_epoch(SystemTime::now()).as_millis() as u64
}

/// Becerinin saklanan eski hâllerinin klasörü. Becerilerle birlikte paketlenmesin diye `veri/` altındadır.
pub fn skill_history_dir(skills_dir: &Path, name: &str) -> PathBuf {
    skills_dir.parent().unwrap_or(skills_dir).join("veri").join("beceri-gecmisi").join(name.to_ascii_lowercase())
}

/// `<an>.md` eski metin, `<an>` silinmiş klasör; en yeni önce.
pub(super) fn versions_in(dir: &Path) -> Vec<(u64, PathBuf)> {
    let stamp = |p: &Path| p.file_stem()?.to_str()?.parse().ok();
    let mut found: Vec<(u64, PathBuf)> =
        fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| Some((stamp(&e.path())?, e.path()))).collect();
    found.sort_by_key(|(ms, _)| std::cmp::Reverse(*ms));
    found
}

pub(super) fn new_version_path(skills_dir: &Path, name: &str, ext: &str) -> io::Result<PathBuf> {
    let dir = skill_history_dir(skills_dir, name);
    fs::create_dir_all(&dir)?;
    let mut ms = now_ms().max(versions_in(&dir).first().map_or(0, |(ms, _)| ms + 1));
    while dir.join(format!("{ms}{ext}")).exists() {
        ms += 1;
    }
    Ok(dir.join(format!("{ms}{ext}")))
}

/// Fazla sürümleri ve süresi dolmuş silinmiş becerileri atar. Hata önemli değildir, sonraki kayıtta yinelenir.
pub(super) fn forget_old(skills_dir: &Path, name: &str) {
    let remove = |path: &Path| if path.is_dir() { fs::remove_dir_all(path) } else { fs::remove_file(path) };
    for (_, path) in versions_in(&skill_history_dir(skills_dir, name)).into_iter().skip(MAX_VERSIONS) {
        let _ = remove(&path);
    }
    let limit = now_ms().saturating_sub(DELETED_KEPT.as_millis() as u64);
    let Some(root) = skill_history_dir(skills_dir, name).parent().map(Path::to_path_buf) else { return };
    for entry in fs::read_dir(root).into_iter().flatten().flatten() {
        let alive = skills_dir.join(entry.file_name()).is_dir();
        let old = versions_in(&entry.path());
        if !alive && old.first().is_none_or(|(ms, _)| *ms < limit) {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

pub(super) fn skill_dir(skills_dir: &Path, name: &str) -> Result<PathBuf, &'static str> {
    if !is_valid_skill_name(name) {
        return Err(INVALID_NAME);
    }
    safe_resolve_under(skills_dir, name).filter(|d| d != skills_dir).ok_or(INVALID_NAME)
}

pub(super) fn write_skill(skills_dir: &Path, name: &str, content: &str) -> Result<(), String> {
    if !is_valid_skill_name(name) {
        return Err("Geçersiz beceri adı (yalnızca a-z, 0-9, '-' ve '_'; en fazla 64 karakter)".to_string());
    }
    if content.trim().is_empty() {
        return Err("Beceri içeriği boş olamaz".to_string());
    }
    if content.len() > MAX_SKILL_BYTES {
        return Err(format!("Beceri içeriği en fazla {} KB olabilir", MAX_SKILL_BYTES / 1024));
    }
    let dir = skill_dir(skills_dir, name)?;
    let is_link = |p: &Path| fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink());
    let md = dir.join("SKILL.md");
    if is_link(&dir) || is_link(&md) {
        return Err("Bağlantı (symlink) olan beceriye yazılamaz".to_string());
    }
    match fs::read(&md) {
        Ok(old) if old == content.as_bytes() => return Ok(()),
        Ok(old) => {
            new_version_path(skills_dir, name, ".md")
                .and_then(|path| minus_core::write_atomic(&path, &old))
                .map_err(|e| format!("Becerinin önceki hâli saklanamadı, kaydedilmedi: {e}"))?;
            forget_old(skills_dir, name);
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("Becerinin önceki hâli okunamadı, kaydedilmedi: {e}")),
    }
    minus_core::write_atomic(&md, content.as_bytes()).map_err(|e| format!("Beceri kaydedilemedi: {e}"))
}

/// Beceriyi olduğu gibi kaydeder; değişen dosyanın önceki hâli geçmişe alınır.
pub fn save_skill(skills_dir: &Path, name: &str, content: &str) -> Result<(), String> {
    let _lock = write_lock();
    write_skill(skills_dir, name.trim(), content)
}

/// Beceriyi klasörüyle birlikte geçmişe taşır. Taşıma tek adımdır: dosyası kullanımda olan beceri yarım silinmez.
/// `false`: böyle bir beceri yoktu.
pub fn delete_skill(skills_dir: &Path, name: &str) -> Result<bool, &'static str> {
    let name = name.trim();
    let _lock = write_lock();
    let dir = skill_dir(skills_dir, name)?;
    let meta = match fs::symlink_metadata(&dir) {
        Ok(meta) => meta,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(_) => return Err("Beceri dizini okunamadı"),
    };
    if meta.file_type().is_symlink() {
        fs::remove_dir(&dir).or_else(|_| fs::remove_file(&dir)).map_err(|_| "Beceri bağlantısı silinemedi")?;
        return Ok(true);
    }
    if !meta.is_dir() {
        return Ok(false);
    }
    let to = new_version_path(skills_dir, name, "").map_err(|_| "Becerinin son hâli saklanamadı, silinmedi")?;
    fs::rename(&dir, &to).map_err(|_| "Beceri silinemedi (dosyaları kullanımda olabilir)")?;
    forget_old(skills_dir, name);
    Ok(true)
}

/// `create_skill` sonucu.
#[derive(Debug)]
pub struct WrittenSkill {
    pub name: String,
    pub version: String,
    /// Aynı adlı beceri vardı; önceki hâli geçmişte.
    pub updated: bool,
    /// Diske yazılan metin.
    pub content: String,
}

/// Ajanın yazdığı beceri: ad klasör adına çevrilir, YAML başlığı tamamlanır, sürüm ilerler. Aynı adlı beceri
/// güncellenirken verilmeyen açıklama ve bilinmeyen başlık alanları korunur.
pub fn create_skill(skills_dir: &Path, raw_name: &str, description: &str, content: &str) -> Result<WrittenSkill, String> {
    let name = skill_slug(raw_name);
    let content = content.trim();
    if !is_valid_skill_name(&name) || content.is_empty() {
        return Err("create_skill için geçerli name ve content gerekli.".to_string());
    }
    let _lock = write_lock();
    let md = skill_dir(skills_dir, &name)?.join("SKILL.md");
    let old = match fs::read_to_string(&md) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("Var olan beceri okunamadı, değiştirilmedi: {e}")),
    };
    let old_yaml = old.as_deref().and_then(split_frontmatter).map_or("", |(yaml, _)| yaml);
    let (new_yaml, body) = split_frontmatter(content).unwrap_or(("", content));
    let version = version_of(new_yaml).unwrap_or_else(|| match &old {
        Some(_) => next_version(&version_of(old_yaml).unwrap_or_else(|| "1.0".into())),
        None => "1.0".into(),
    });
    let text_of = |yaml: &str| extract_skill_description(&format!("---\n{yaml}\n---\n"));
    let description = [text_of(new_yaml), one_line(description), text_of(old_yaml)].into_iter().find(|d| !d.is_empty()).unwrap_or_else(|| name.clone());
    let keep = if new_yaml.is_empty() { old_yaml } else { new_yaml };
    let full = format!("{}\n{}\n", build_frontmatter(&name, &clip(&description, MAX_DESCRIPTION_CHARS), &version, keep), body.trim());
    write_skill(skills_dir, &name, &full)?;
    Ok(WrittenSkill { name, version, updated: old.is_some(), content: full })
}

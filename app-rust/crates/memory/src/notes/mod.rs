//! Notlar: `notlar/` klasöründeki düz `.md` ve `.txt` dosyaları. Kullanıcı aynı dosyaları başka bir düzenleyicide de
//! açabildiği için tek gerçek kaynak dosyadır; arama dizini bellekte tutulur ve değişen dosyadan yenilenir.
//! Üzerine yazılan ve silinen her notun önceki hâli `notlar/.gecmis/<not adı>/` altında kalır.

mod index;

use minus_core::safe_resolve_under;
use serde_json::{json, Value};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
    time::{Duration, SystemTime},
};

/// Maksimum not dosya boyutu.
pub const MAX_NOTE_BYTES: usize = 2 * 1024 * 1024;
/// Windows'ta tek dosya adı 255 UTF-16 birimi; `.md` ve geçici ad için pay bırakılır.
const MAX_NOTE_NAME_UTF16: usize = 200;
const HISTORY_DIR: &str = ".gecmis";
const MAX_VERSIONS: usize = 30;
/// Silinmiş notun son hâli bu kadar süre geri alınabilir.
const DELETED_KEPT: Duration = Duration::from_secs(90 * 24 * 3600);

const INVALID: &str = "Geçersiz not";
const MISSING: &str = "Not bulunamadı";

/// Kaydetme, silme ve geçmiş aynı anda ilerlemez; iki kayıt birbirinin önceki hâlini atlamaz.
fn write_lock() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

fn is_valid_name(name: &str) -> bool {
    let t = name.trim();
    if t.is_empty() || t.starts_with('.') || t.ends_with('.') || t.encode_utf16().count() > MAX_NOTE_NAME_UTF16 {
        return false;
    }
    if t.chars().any(|c| c.is_control() || matches!(c, '/' | '\\' | '<' | '>' | ':' | '"' | '|' | '?' | '*')) {
        return false;
    }
    let stem = t.split('.').next().unwrap_or(t).trim_end().to_ascii_uppercase();
    let numbered = |p: &str| stem.strip_prefix(p).is_some_and(|n| matches!(n, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"));
    !(matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || numbered("COM") || numbered("LPT"))
}

fn has_note_extension(name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    low.ends_with(".md") || low.ends_with(".txt")
}

/// Klasördeki not dosyaları: gizli, bağlantı ve başka türdeki dosyalar hariç.
fn note_files(notes_dir: &Path) -> impl Iterator<Item = (String, PathBuf, fs::Metadata)> {
    fs::read_dir(notes_dir).into_iter().flatten().flatten().filter_map(|entry| {
        let name = entry.file_name().into_string().ok()?;
        if name.starts_with('.') || !has_note_extension(&name) {
            return None;
        }
        // Windows'ta bu bilgi klasör listesiyle birlikte gelir, dosya başına ayrı erişim olmaz.
        let meta = entry.metadata().ok()?;
        meta.is_file().then(|| (name, entry.path(), meta))
    })
}

fn millis(time: SystemTime) -> u64 {
    time.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

pub fn list_notes(notes_dir: &Path) -> Vec<Value> {
    let mut notes: Vec<(Vec<u32>, Value)> = note_files(notes_dir)
        .map(|(name, _, meta)| {
            let modified = meta.modified().map_or(0, millis);
            (crate::sort_key_tr(&name), json!({ "name": name, "size": meta.len(), "modified_ms": modified }))
        })
        .collect();
    notes.sort_by(|a, b| a.0.cmp(&b.0));
    notes.into_iter().map(|(_, v)| v).collect()
}

/// Uzantısı yazılmamış adı da bulur: `plan` → `plan.md`. `None`: böyle bir not yok.
fn locate(notes_dir: &Path, name: &str) -> Result<Option<(String, PathBuf)>, &'static str> {
    if !is_valid_name(name) {
        return Err(INVALID);
    }
    let name = name.trim();
    let tries = if has_note_extension(name) { vec![name.to_string()] } else { vec![name.to_string(), format!("{name}.md"), format!("{name}.txt")] };
    for candidate in tries {
        let path = safe_resolve_under(notes_dir, &candidate).ok_or(INVALID)?;
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.file_type().is_symlink() => return Err(INVALID),
            Ok(meta) if meta.is_file() => return Ok(Some((candidate, path))),
            _ => {}
        }
    }
    Ok(None)
}

fn read_text(path: &Path) -> Result<String, &'static str> {
    if fs::metadata(path).is_ok_and(|m| m.len() > MAX_NOTE_BYTES as u64) {
        return Err("Not boyutu 2 MB sınırını aşıyor");
    }
    fs::read_to_string(path).map_err(|_| "Not okunamadı")
}

/// Olmayan not hata döner; boş metin yalnızca gerçekten boş notun içeriğidir.
pub fn read_note(notes_dir: &Path, name: &str) -> Result<String, &'static str> {
    let (_, path) = locate(notes_dir, name)?.ok_or(MISSING)?;
    read_text(&path)
}

/// Notu kaydeder ve kullanılan dosya adını döner. Değişen notun önceki hâli geçmişe alınır; alınamazsa kayıt yapılmaz.
pub fn save_note(notes_dir: &Path, raw_name: &str, content: &str) -> Result<String, String> {
    let mut name = raw_name.trim().to_string();
    if name.is_empty() {
        return Err("Dosya adı gerekli".to_string());
    }
    if !is_valid_name(&name) {
        return Err("Geçersiz dosya adı (alt klasör ya da özel karakter içeremez, en fazla 200 karakter)".to_string());
    }
    if content.len() > MAX_NOTE_BYTES {
        return Err(format!("Not içeriği {} MB sınırını aşıyor", MAX_NOTE_BYTES / (1024 * 1024)));
    }
    if !has_note_extension(&name) {
        name.push_str(".md");
    }
    let path = safe_resolve_under(notes_dir, &name).ok_or_else(|| "Geçersiz dosya adı".to_string())?;
    fs::create_dir_all(notes_dir).map_err(|e| format!("Not klasörü oluşturulamadı: {e}"))?;
    let _lock = write_lock();
    match fs::symlink_metadata(&path) {
        Ok(meta) if meta.file_type().is_symlink() => return Err("Symlink not üzerine yazılamaz".to_string()),
        Ok(meta) if meta.is_file() => {
            let old = fs::read(&path).map_err(|e| format!("Notun önceki hâli okunamadı, kaydedilmedi: {e}"))?;
            if old == content.as_bytes() {
                return Ok(name);
            }
            keep_version(notes_dir, &name, &old).map_err(|e| format!("Notun önceki hâli saklanamadı, kaydedilmedi: {e}"))?;
        }
        _ => {}
    }
    minus_core::write_atomic(&path, content.as_bytes()).map_err(|e| format!("Not kaydedilemedi: {e}"))?;
    Ok(name)
}

/// Notu siler; son hâli geçmişte kalır. `false`: böyle bir not yoktu.
pub fn delete_note(notes_dir: &Path, raw_name: &str) -> Result<bool, &'static str> {
    let _lock = write_lock();
    let Some((name, path)) = locate(notes_dir, raw_name)? else { return Ok(false) };
    let to = new_version_path(notes_dir, &name).map_err(|_| "Notun son hâli saklanamadı, silinmedi")?;
    fs::rename(&path, &to).map_err(|_| "Not silinemedi")?;
    forget_old(notes_dir, &name);
    Ok(true)
}

/// Notun saklanan bir önceki hâli.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteVersion {
    /// Saklandığı an; aynı zamanda sürümün kimliği.
    pub saved_ms: u64,
    pub size: u64,
}

fn history_of(notes_dir: &Path, name: &str) -> PathBuf {
    // Windows'ta `Plan.md` ile `plan.md` aynı dosyadır, geçmişleri de ortaktır.
    notes_dir.join(HISTORY_DIR).join(name.to_lowercase())
}

fn versions_in(dir: &Path) -> Vec<(NoteVersion, PathBuf)> {
    let mut found: Vec<_> = fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|entry| {
        let saved_ms = entry.path().file_stem()?.to_str()?.parse().ok()?;
        let size = entry.metadata().ok().filter(fs::Metadata::is_file)?.len();
        Some((NoteVersion { saved_ms, size }, entry.path()))
    }).collect();
    found.sort_by_key(|(v, _)| std::cmp::Reverse(v.saved_ms));
    found
}

fn new_version_path(notes_dir: &Path, name: &str) -> io::Result<PathBuf> {
    let dir = history_of(notes_dir, name);
    fs::create_dir_all(&dir)?;
    let mut ms = millis(SystemTime::now());
    while dir.join(format!("{ms}.md")).exists() {
        ms += 1;
    }
    Ok(dir.join(format!("{ms}.md")))
}

fn keep_version(notes_dir: &Path, name: &str, content: &[u8]) -> io::Result<()> {
    minus_core::write_atomic(&new_version_path(notes_dir, name)?, content)?;
    forget_old(notes_dir, name);
    Ok(())
}

/// Fazla sürümleri ve süresi dolmuş silinmiş notları atar. Hata önemli değildir, sonraki kayıtta yinelenir.
fn forget_old(notes_dir: &Path, name: &str) {
    for (_, path) in versions_in(&history_of(notes_dir, name)).into_iter().skip(MAX_VERSIONS) {
        let _ = fs::remove_file(path);
    }
    let limit = millis(SystemTime::now()).saturating_sub(DELETED_KEPT.as_millis() as u64);
    for entry in fs::read_dir(notes_dir.join(HISTORY_DIR)).into_iter().flatten().flatten() {
        let dir = entry.path();
        if !notes_dir.join(entry.file_name()).exists() && versions_in(&dir).first().is_none_or(|(v, _)| v.saved_ms < limit) && dir.is_dir() {
            let _ = fs::remove_dir_all(dir);
        }
    }
}

/// Saklanan sürümler, en yenisi başta. Silinmiş not için de çalışır.
pub fn note_versions(notes_dir: &Path, name: &str) -> Result<Vec<NoteVersion>, &'static str> {
    if !is_valid_name(name) {
        return Err(INVALID);
    }
    let name = name.trim();
    let names = if has_note_extension(name) { vec![name.to_string()] } else { vec![format!("{name}.md"), format!("{name}.txt")] };
    Ok(names.iter().map(|n| versions_in(&history_of(notes_dir, n))).find(|v| !v.is_empty()).unwrap_or_default().into_iter().map(|(v, _)| v).collect())
}

/// `back` kadar önceki sürümün metni: 1 en son saklanan.
pub fn read_note_version(notes_dir: &Path, name: &str, back: usize) -> Result<String, &'static str> {
    let versions = note_versions(notes_dir, name)?;
    let wanted = back.checked_sub(1).and_then(|i| versions.get(i)).ok_or("Bu notun böyle bir önceki sürümü yok")?;
    let name = name.trim();
    let names = if has_note_extension(name) { vec![name.to_string()] } else { vec![format!("{name}.md"), format!("{name}.txt")] };
    let path = names.iter().map(|n| history_of(notes_dir, n).join(format!("{}.md", wanted.saved_ms))).find(|p| p.is_file()).ok_or(MISSING)?;
    read_text(&path)
}

/// Bulunamayan ada en çok benzeyen not adları.
pub fn similar_notes(notes_dir: &Path, name: &str, limit: usize) -> Vec<String> {
    let wanted = index::fold(name);
    let stem = wanted.trim_end_matches(".md").trim_end_matches(".txt");
    let mut close: Vec<(usize, String)> = note_files(notes_dir).filter_map(|(n, _, _)| {
        let folded = index::fold(&n);
        let other = folded.trim_end_matches(".md").trim_end_matches(".txt");
        let distance = if other.contains(stem) || stem.contains(other) { 0 } else { index::edit_distance(stem, other, 1 + stem.chars().count() / 3)? };
        Some((distance, n))
    }).collect();
    close.sort();
    close.into_iter().take(limit).map(|(_, n)| n).collect()
}

/// Notlarda tam metin araması. Türkçe harf, ek ve küçük yazım hatası aramayı bozmaz.
pub fn search_notes(notes_dir: &Path, query: &str, limit: usize) -> Vec<Value> {
    if limit == 0 || !notes_dir.is_dir() {
        return Vec::new();
    }
    index::search(notes_dir, query, limit)
        .into_iter()
        .map(|hit| json!({ "name": hit.name, "score": (hit.score * 100.0).round() / 100.0, "line": hit.line, "snippet": hit.snippet }))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(PathBuf);
    impl Dir {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("minus_notes_{tag}_{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn names(hits: &[Value]) -> Vec<&str> {
        hits.iter().filter_map(|h| h["name"].as_str()).collect()
    }

    #[test]
    fn a_missing_note_is_an_error_and_an_empty_one_is_not() {
        let d = Dir::new("missing");
        save_note(&d.0, "boş", "").unwrap();
        assert_eq!(read_note(&d.0, "boş").unwrap(), "");
        assert_eq!(read_note(&d.0, "yok"), Err("Not bulunamadı"));
        save_note(&d.0, "Toplantı notları", "x").unwrap();
        assert_eq!(similar_notes(&d.0, "toplanti notlari.md", 3), ["Toplantı notları.md"]);
        assert_eq!(similar_notes(&d.0, "toplnti notları", 3), ["Toplantı notları.md"]);
    }

    #[test]
    fn overwriting_or_deleting_keeps_the_previous_text() {
        let d = Dir::new("history");
        save_note(&d.0, "plan", "bir").unwrap();
        assert!(note_versions(&d.0, "plan").unwrap().is_empty(), "yeni notun geçmişi yoktur");
        save_note(&d.0, "plan", "bir").unwrap();
        assert!(note_versions(&d.0, "plan").unwrap().is_empty(), "aynı metin sürüm üretmez");
        save_note(&d.0, "plan", "iki").unwrap();
        save_note(&d.0, "plan.md", "üç").unwrap();
        assert_eq!(read_note_version(&d.0, "plan", 1).unwrap(), "iki");
        assert_eq!(read_note_version(&d.0, "plan", 2).unwrap(), "bir");
        assert!(read_note_version(&d.0, "plan", 3).is_err() && read_note_version(&d.0, "plan", 0).is_err());
        assert_eq!(delete_note(&d.0, "plan"), Ok(true));
        assert!(read_note(&d.0, "plan").is_err());
        assert_eq!(read_note_version(&d.0, "plan", 1).unwrap(), "üç");
        assert!(list_notes(&d.0).is_empty(), "geçmiş not listesine karışmaz");
        assert!(search_notes(&d.0, "üç", 5).is_empty());
        for i in 0..40 {
            save_note(&d.0, "çok", &i.to_string()).unwrap();
        }
        assert_eq!(note_versions(&d.0, "çok").unwrap().len(), MAX_VERSIONS);
        assert_eq!(read_note_version(&d.0, "çok", 1).unwrap(), "38");
    }

    #[test]
    fn long_deleted_notes_are_finally_forgotten() {
        let d = Dir::new("expire");
        let old = history_of(&d.0, "eski.md");
        fs::create_dir_all(&old).unwrap();
        fs::write(old.join("1000.md"), "çok eski").unwrap();
        save_note(&d.0, "a", "1").unwrap();
        save_note(&d.0, "a", "2").unwrap();
        assert!(!old.exists());
        assert_eq!(note_versions(&d.0, "a").unwrap().len(), 1);
    }

    #[test]
    fn parallel_saves_lose_nothing() {
        let d = Dir::new("parallel");
        std::thread::scope(|s| {
            for i in 0..8 {
                let dir = &d.0;
                s.spawn(move || save_note(dir, "ortak", &format!("yazar {i}")).unwrap());
            }
        });
        let mut all: Vec<String> = (1..=7).map(|b| read_note_version(&d.0, "ortak", b).unwrap()).collect();
        all.push(read_note(&d.0, "ortak").unwrap());
        all.sort();
        assert_eq!(all, (0..8).map(|i| format!("yazar {i}")).collect::<Vec<_>>());
    }

    #[test]
    fn names_that_windows_cannot_hold_are_refused() {
        let d = Dir::new("names");
        for bad in ["", "..", "a/b", "a\\b", "con", "NUL.md", "com1.txt", "a:b", "soru?", ".gizli", "satır\nsonu", &"ş".repeat(201)] {
            assert!(save_note(&d.0, bad, "x").is_err(), "{bad:?}");
            assert!(read_note(&d.0, bad).is_err() && delete_note(&d.0, bad).is_err() && note_versions(&d.0, bad).is_err(), "{bad:?}");
        }
        assert_eq!(save_note(&d.0, " İğne ve ıhlamur ", "x").unwrap(), "İğne ve ıhlamur.md");
    }

    #[test]
    fn search_ranks_by_meaning_of_the_words_not_by_file_order() {
        let d = Dir::new("search");
        save_note(&d.0, "a-uzun", &format!("sunucu {}", "alakasız dolgu metni ".repeat(400))).unwrap();
        save_note(&d.0, "b-tarif", "Mercimek çorbası tarifi.\nÖnce soğanı kavur.").unwrap();
        save_note(&d.0, "z-sunucu", "# Yedek sunucu\nIğdır'daki sunucunun yedeği gece alınır.").unwrap();
        assert_eq!(names(&search_notes(&d.0, "sunucu", 5)), ["z-sunucu.md", "a-uzun.md"]);
        assert_eq!(names(&search_notes(&d.0, "IĞDIR sunucuları yedek", 5))[0], "z-sunucu.md");
        // Ek, aksan ve yazım hatası
        assert_eq!(names(&search_notes(&d.0, "çorbalar", 5)), ["b-tarif.md"]);
        assert_eq!(names(&search_notes(&d.0, "corbasi", 5)), ["b-tarif.md"]);
        assert_eq!(names(&search_notes(&d.0, "merciemk", 5)), ["b-tarif.md"]);
        assert!(search_notes(&d.0, "bambaşka", 5).is_empty());
        let hit = &search_notes(&d.0, "soğan", 5)[0];
        assert_eq!((hit["line"].as_u64(), hit["snippet"].as_str()), (Some(2), Some("Önce soğanı kavur.")));
    }

    #[test]
    fn the_index_follows_the_files() {
        let d = Dir::new("follow");
        save_note(&d.0, "bir", "elma").unwrap();
        assert_eq!(names(&search_notes(&d.0, "elma", 5)), ["bir.md"]);
        // Başka bir düzenleyici yazdı
        fs::write(d.0.join("bir.md"), "armut burada").unwrap();
        fs::write(d.0.join("iki.txt"), "\u{feff}elma").unwrap();
        fs::write(d.0.join("bozuk.md"), [0xff, 0xfe, 0x00, 0x80]).unwrap();
        assert_eq!(names(&search_notes(&d.0, "elma", 5)), ["iki.txt"]);
        assert_eq!(names(&search_notes(&d.0, "armut", 5)), ["bir.md"]);
        fs::remove_file(d.0.join("iki.txt")).unwrap();
        assert!(search_notes(&d.0, "elma", 5).is_empty());
    }
}

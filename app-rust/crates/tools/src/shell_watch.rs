//! Kabuk komutunun değiştirdiği ya da sildiği metin dosyalarının önceki hâlini dosya geçmişine koyar.
//! Komuttan önce klasörün içeriği hatırlanır; sonraki komutlarda yalnız değişen dosya yeniden okunur.

use crate::sandbox::FileHistory;
use crate::search::{text_files, PathFilter};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

const MAX_FILES: usize = 3_000;
const MAX_TOTAL_BYTES: u64 = 32 * 1024 * 1024;
const MAX_FILE_BYTES: u64 = 1024 * 1024;
const FIRST_SCAN: Duration = Duration::from_millis(700);
/// Aynı anda hatırlanan klasör sayısı; sohbetler çoğunlukla tek klasörde çalışır.
const MAX_ROOTS: usize = 3;

struct Seen {
    size: u64,
    modified: SystemTime,
    content: Arc<[u8]>,
}

enum Folder {
    Files(HashMap<PathBuf, Seen>),
    /// Her komutta yeniden gezilmesi pahalı olan klasör.
    TooBig,
}

#[derive(Default)]
pub struct ShellWatch {
    folders: Mutex<Vec<(PathBuf, Folder)>>,
}

impl ShellWatch {
    /// Komuttan önce çağrılır: klasörün şimdiki içeriğini hatırlar. Klasör çok büyükse `false` döner.
    pub fn before(&self, root: &Path, blocked: PathFilter) -> bool {
        let mut folders = self.folders.lock().unwrap_or_else(|e| e.into_inner());
        let known = folders.iter().position(|(r, _)| r == root).map(|i| folders.remove(i).1);
        let old = match known {
            Some(Folder::TooBig) => {
                folders.push((root.to_path_buf(), Folder::TooBig));
                return false;
            }
            Some(Folder::Files(files)) => files,
            None => HashMap::new(),
        };
        let scanned = scan(root, old, blocked);
        let usable = scanned.is_some();
        if folders.len() >= MAX_ROOTS {
            folders.remove(0);
        }
        folders.push((root.to_path_buf(), scanned.map_or(Folder::TooBig, Folder::Files)));
        usable
    }

    /// Komuttan sonra çağrılır: değişen ve silinen dosyaların önceki hâlini `history` içine yazar, yollarını döner.
    pub fn after(&self, root: &Path, turn: &str, history: &FileHistory, blocked: PathFilter) -> Vec<PathBuf> {
        let folders = self.folders.lock().unwrap_or_else(|e| e.into_inner());
        let Some((_, Folder::Files(files))) = folders.iter().find(|(r, _)| r == root) else {
            return Vec::new();
        };
        let mut changed: Vec<PathBuf> = Vec::new();
        // Klasörü bir kez listelemek her dosyayı tek tek sormaktan kat kat hızlıdır; listede olmayan (silinmiş
        // ya da artık yok sayılan) dosyaya ayrıca bakılır.
        let listed: HashMap<PathBuf, (u64, SystemTime)> =
            text_files(root, MAX_FILES, Instant::now() + FIRST_SCAN, blocked).unwrap_or_default().into_iter().map(|(p, size, time)| (p, (size, time))).collect();
        for (path, seen) in files {
            let state = listed.get(path).copied().or_else(|| std::fs::metadata(path).ok().map(|m| (m.len(), m.modified().unwrap_or(SystemTime::UNIX_EPOCH))));
            if state == Some((seen.size, seen.modified)) {
                continue;
            }
            let now = state.and_then(|_| std::fs::read(path).ok());
            // Yalnız dokunulmuş (içeriği aynı) dosya değişmiş sayılmaz. Açılamayan dosya silinmiş değildir.
            if now.as_deref() == Some(&seen.content[..]) || now.is_none() && path.exists() {
                continue;
            }
            history.record_outside_edit(path, turn, &seen.content, now.as_deref());
            changed.push(path.clone());
        }
        changed.sort();
        changed
    }
}

fn scan(root: &Path, mut old: HashMap<PathBuf, Seen>, blocked: PathFilter) -> Option<HashMap<PathBuf, Seen>> {
    let deadline = Instant::now() + FIRST_SCAN;
    let listed = text_files(root, MAX_FILES, deadline, blocked)?;
    let mut files = HashMap::with_capacity(listed.len());
    let mut total = 0u64;
    for (path, size, modified) in listed {
        if size > MAX_FILE_BYTES {
            continue;
        }
        total += size;
        if total > MAX_TOTAL_BYTES || Instant::now() > deadline {
            return None;
        }
        let same = old.remove(&path).filter(|s| s.size == size && s.modified == modified);
        let seen = match same {
            Some(seen) => seen,
            None => match std::fs::read(&path) {
                Ok(content) => Seen { size, modified, content: content.into() },
                Err(_) => continue,
            },
        };
        files.insert(path, seen);
    }
    Some(files)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn folder(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("minus_kabuk_{tag}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("alt")).unwrap();
        dir
    }
    fn open() -> PathFilter {
        Arc::new(|p: &Path| p.ends_with("gizli.txt"))
    }

    #[test]
    fn files_changed_or_deleted_by_a_command_can_be_restored() {
        let dir = folder("geri");
        let (a, b, c, secret) = (dir.join("a.txt"), dir.join("alt").join("ığüş.txt"), dir.join("c.txt"), dir.join("gizli.txt"));
        for f in [&a, &b, &c, &secret] {
            fs::write(f, format!("ilk {}", f.display())).unwrap();
        }
        let (watch, history) = (ShellWatch::default(), FileHistory::default());
        assert!(watch.before(&dir, open()));
        fs::write(&a, "komut bozdu").unwrap();
        fs::remove_dir_all(dir.join("alt")).unwrap();
        fs::write(&secret, "başka").unwrap();
        let changed = watch.after(&dir, "tur", &history, open());
        assert_eq!(changed, [a.clone(), b.clone()]);
        assert!(history.undo_last_turn(&a).unwrap() && history.undo_last_turn(&b).unwrap());
        assert_eq!(fs::read_to_string(&a).unwrap(), format!("ilk {}", a.display()));
        assert_eq!(fs::read_to_string(&b).unwrap(), format!("ilk {}", b.display()), "silinen klasör de geri gelir");

        // Sonraki komut: değişmeyen dosya yeniden okunmaz, yeni hâl esas alınır.
        fs::write(&c, "elle").unwrap();
        assert!(watch.before(&dir, open()));
        fs::write(&c, "ikinci komut").unwrap();
        assert_eq!(watch.after(&dir, "tur2", &history, open()), std::slice::from_ref(&c));
        // Kullanıcı sonradan değiştirdiyse geri alma onu ezmez.
        fs::write(&c, "kullanıcı").unwrap();
        assert!(history.undo_last_turn(&c).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_huge_folder_is_skipped_once_and_for_all() {
        let dir = folder("buyuk");
        for i in 0..MAX_FILES + 5 {
            fs::write(dir.join(format!("{i}.txt")), "x").unwrap();
        }
        let watch = ShellWatch::default();
        assert!(!watch.before(&dir, open()));
        let t = Instant::now();
        assert!(!watch.before(&dir, open()) && t.elapsed() < Duration::from_millis(20));
        assert!(watch.after(&dir, "", &FileHistory::default(), open()).is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
}

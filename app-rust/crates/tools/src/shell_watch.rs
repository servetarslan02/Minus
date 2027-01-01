//! Kabuk komutunun değiştirdiği ya da sildiği metin dosyalarının önceki hâlini dosya geçmişine koyar.
//! Komuttan önce klasörün içeriği hatırlanır; sonraki komutlarda yalnız değişen dosya yeniden okunur.

use crate::sandbox::{content_fingerprint, FileHistory};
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
/// Büyük görünen klasöre, gezmesinin aldığı sürenin bu katı kadar sonra yeniden bakılır.
const RETRY_COST: u32 = 100;

#[derive(Clone)]
struct Seen {
    size: u64,
    modified: SystemTime,
    content: Arc<[u8]>,
}

type Files = HashMap<PathBuf, Seen>;

enum Folder {
    Files(Arc<Files>),
    /// Her komutta yeniden gezilmesi pahalı olan klasör.
    TooBig { looked: Instant, cost: Duration, modified: Option<SystemTime> },
}

/// Bir komuttan önceki hâl. Komutun kendisinindir: aynı klasörde üst üste binen komutlar birbirininkini bozmaz.
pub struct Before(Arc<Files>);

pub struct ShellWatch {
    folders: Mutex<Vec<(PathBuf, Folder)>>,
    /// Komutu bekletebilecek en uzun gezme süresi.
    patience: Duration,
}

impl Default for ShellWatch {
    fn default() -> Self {
        Self { folders: Mutex::default(), patience: FIRST_SCAN }
    }
}

impl ShellWatch {
    /// Komuttan önce çağrılır: klasörün şimdiki içeriğini hatırlar. Klasör çok büyükse `None` döner.
    pub fn before(&self, root: &Path, blocked: PathFilter) -> Option<Before> {
        let modified = std::fs::metadata(root).and_then(|m| m.modified()).ok();
        let old = match self.folders.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(r, _)| r == root) {
            Some((_, Folder::TooBig { looked, cost, modified: then })) => {
                let changed = *then != modified && *cost < FIRST_SCAN / 2;
                if !changed && looked.elapsed() < *cost * RETRY_COST {
                    return None;
                }
                Arc::default()
            }
            Some((_, Folder::Files(files))) => files.clone(),
            None => Arc::default(),
        };
        let started = Instant::now();
        let scanned = scan(root, &old, self.patience, blocked).map(Arc::new);
        let folder = match &scanned {
            Some(files) => Folder::Files(files.clone()),
            None => Folder::TooBig { looked: Instant::now(), cost: started.elapsed(), modified },
        };
        let mut folders = self.folders.lock().unwrap_or_else(|e| e.into_inner());
        folders.retain(|(r, _)| r != root);
        if folders.len() >= MAX_ROOTS {
            folders.remove(0);
        }
        folders.push((root.to_path_buf(), folder));
        scanned.map(Before)
    }
}

impl Before {
    /// Komuttan sonra çağrılır: değişen ve silinen dosyaların önceki hâlini `history` içine yazar, yollarını döner.
    pub fn after(self, root: &Path, turn: &str, history: &FileHistory, blocked: PathFilter) -> Vec<PathBuf> {
        let mut changed = Vec::new();
        // Klasörü bir kez listelemek her dosyayı tek tek sormaktan kat kat hızlıdır; listede olmayan (silinmiş
        // ya da artık yok sayılan) dosyaya ayrıca bakılır.
        let listed: HashMap<PathBuf, (u64, SystemTime)> =
            text_files(root, MAX_FILES, Instant::now() + FIRST_SCAN, blocked).unwrap_or_default().into_iter().map(|(p, size, time)| (p, (size, time))).collect();
        for (path, seen) in self.0.iter() {
            let state = listed.get(path).copied().or_else(|| std::fs::metadata(path).ok().map(|m| (m.len(), m.modified().unwrap_or(SystemTime::UNIX_EPOCH))));
            if state == Some((seen.size, seen.modified)) {
                continue;
            }
            let now = match std::fs::read(path) {
                // Yalnız dokunulmuş (içeriği aynı) dosya değişmiş sayılmaz.
                Ok(now) if now[..] == seen.content[..] => continue,
                Ok(now) => Some(content_fingerprint(&now)),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                // Açılamayan dosya silinmiş değildir.
                Err(_) => continue,
            };
            changed.push((path.clone(), seen.content.clone(), now));
        }
        changed.sort_by(|a, b| a.0.cmp(&b.0));
        if !changed.is_empty() {
            history.record_outside_edits(turn, &changed);
        }
        changed.into_iter().map(|(path, _, _)| path).collect()
    }
}

fn scan(root: &Path, old: &Files, patience: Duration, blocked: PathFilter) -> Option<Files> {
    let deadline = Instant::now() + patience;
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
        let seen = match old.get(&path).filter(|s| s.size == size && s.modified == modified) {
            Some(seen) => seen.clone(),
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
        let before = watch.before(&dir, open()).unwrap();
        fs::write(&a, "komut bozdu").unwrap();
        fs::remove_dir_all(dir.join("alt")).unwrap();
        fs::write(&secret, "başka").unwrap();
        let changed = before.after(&dir, "tur", &history, open());
        assert_eq!(changed, [a.clone(), b.clone()]);
        assert!(history.undo_last_turn(&a).unwrap() && history.undo_last_turn(&b).unwrap());
        assert_eq!(fs::read_to_string(&a).unwrap(), format!("ilk {}", a.display()));
        assert_eq!(fs::read_to_string(&b).unwrap(), format!("ilk {}", b.display()), "silinen klasör de geri gelir");

        // Sonraki komut: değişmeyen dosya yeniden okunmaz, yeni hâl esas alınır.
        fs::write(&c, "elle").unwrap();
        let before = watch.before(&dir, open()).unwrap();
        fs::write(&c, "ikinci komut").unwrap();
        assert_eq!(before.after(&dir, "tur2", &history, open()), std::slice::from_ref(&c));
        // Kullanıcı sonradan değiştirdiyse geri alma onu ezmez.
        fs::write(&c, "kullanıcı").unwrap();
        assert!(history.undo_last_turn(&c).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_written_in_place_of_a_deleted_one_is_never_overwritten() {
        let dir = folder("yerine");
        let (file, history) = (dir.join("not.txt"), FileHistory::default());
        fs::write(&file, "eski").unwrap();
        let before = ShellWatch::default().before(&dir, open()).unwrap();
        fs::remove_file(&file).unwrap();
        before.after(&dir, "tur", &history, open());
        fs::write(&file, "kullanıcının yeni yazısı").unwrap();
        assert!(history.undo_last_turn(&file).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "kullanıcının yeni yazısı");
        fs::remove_file(&file).unwrap();
        assert!(history.undo_last_turn(&file).unwrap(), "kayıt reddedilince kaybolmaz");
        assert_eq!(fs::read_to_string(&file).unwrap(), "eski");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_command_touching_many_files_keeps_older_records() {
        let dir = folder("cok");
        let data = dir.join("alt");
        let (mine, db) = (data.join("onemli.txt"), dir.join("gecmis.db"));
        fs::write(&mine, "ilk").unwrap();
        for i in 0..1_200 {
            fs::write(data.join(format!("u{i}.txt")), format!("satır {i}\n").repeat(200)).unwrap();
        }
        let history = FileHistory::open(&db);
        history.snapshot_before_turn_edit(&mine, "t1").unwrap();
        fs::write(&mine, "iki").unwrap();
        history.record_written(&mine, b"iki");
        // Meşgul makinede ilk gezme süresini aşabilir; sınanan şey o değil.
        let watch = ShellWatch { patience: Duration::from_secs(60), ..Default::default() };
        let before = watch.before(&data, open()).unwrap();
        for i in 0..1_200 {
            fs::write(data.join(format!("u{i}.txt")), "b").unwrap();
        }
        let started = Instant::now();
        let changed = before.after(&data, "t2", &history, open());
        println!("{} dosya {:?}", changed.len(), started.elapsed());
        assert_eq!(changed.len(), 1_200);
        drop(history);
        let history = FileHistory::open(&db);
        assert!(changed.iter().all(|p| history.snapshot_count(p) == 1), "bildirilen her dosya geri alınabilmeli");
        assert!(history.undo_last_turn(&mine).unwrap(), "önceki düzenlemenin kaydı düşmez");
        drop(history);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn overlapping_commands_keep_their_own_starting_point() {
        let dir = folder("ikili");
        let (file, other, history, watch) = (dir.join("a.txt"), dir.join("b.txt"), FileHistory::default(), ShellWatch::default());
        fs::write(&file, "ilk").unwrap();
        fs::write(&other, "ilk").unwrap();
        let a = watch.before(&dir, open()).unwrap();
        fs::write(&file, "A bozdu").unwrap();
        let b = watch.before(&dir, open()).unwrap();
        fs::write(&other, "B bozdu").unwrap();
        assert_eq!(b.after(&dir, "B", &history, open()), std::slice::from_ref(&other));
        a.after(&dir, "A", &history, open());
        assert_eq!(history.snapshot_count(&other), 1, "aynı değişiklik iki kez yazılmaz");
        assert!(history.undo_last_turn(&file).unwrap() && history.undo_last_turn(&other).unwrap());
        assert_eq!(fs::read_to_string(&file).unwrap() + &fs::read_to_string(&other).unwrap(), "ilkilk");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_huge_folder_is_skipped_cheaply_until_it_shrinks() {
        let dir = folder("buyuk");
        for i in 0..MAX_FILES + 5 {
            fs::write(dir.join(format!("{i}.txt")), "x").unwrap();
        }
        let watch = ShellWatch::default();
        assert!(watch.before(&dir, open()).is_none());
        let t = Instant::now();
        assert!(watch.before(&dir, open()).is_none() && t.elapsed() < Duration::from_millis(20));
        for i in 10..MAX_FILES + 5 {
            fs::remove_file(dir.join(format!("{i}.txt"))).unwrap();
        }
        // Yavaş diskte ilk gezme uzun sürdüyse bekleme de uzundur; sınama onu kısaltır.
        if let Some((_, Folder::TooBig { cost, .. })) = watch.folders.lock().unwrap().first_mut() {
            *cost = (*cost).min(FIRST_SCAN / 4);
        }
        assert!(watch.before(&dir, open()).is_some(), "küçülen klasör yeniden izlenir");
        let _ = fs::remove_dir_all(&dir);
    }
}

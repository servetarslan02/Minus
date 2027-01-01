//! Kabuk komutunun değiştirdiği ya da sildiği metin dosyalarının önceki hâlini dosya geçmişine koyar ve değişen bütün
//! dosyaları arayüz için listeler. Klasör ikisi için bir kez gezilir.
//! Komuttan önce klasörün içeriği hatırlanır; sonraki komutlarda yalnız değişen dosya yeniden okunur.

use crate::sandbox::{content_fingerprint, FileHistory};
use crate::file_watch::{folder_changes, folder_state, FileChange, FolderState};
use crate::search::{list_once, text_files, Listing, PathFilter, FOLDER_STATE_BUDGET};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

const MAX_FILES: usize = 3_000;
/// Değişiklik listesinin sınırı; her tür dosya sayılır.
const MAX_LISTED: usize = 4_000;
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
pub struct Before {
    texts: Option<Arc<Files>>,
    all: Option<FolderState>,
}

pub struct ShellWatch {
    folders: Mutex<Vec<(PathBuf, Folder)>>,
    /// Değişiklik listesi için çok büyük klasörler: her komutta yeniden denenmez.
    crowded: Mutex<HashSet<PathBuf>>,
    /// Komutu bekletebilecek en uzun gezme süresi.
    patience: Duration,
}

impl Default for ShellWatch {
    fn default() -> Self {
        Self { folders: Mutex::default(), crowded: Mutex::default(), patience: FIRST_SCAN }
    }
}

impl ShellWatch {
    /// Komuttan önce çağrılır: klasörün şimdiki içeriğini hatırlar.
    pub fn before(&self, root: &Path, blocked: PathFilter) -> Before {
        let old = self.remembered(root);
        let want_all = !self.crowded.lock().unwrap_or_else(|e| e.into_inner()).contains(root);
        let started = Instant::now();
        let Listing { text, all } = list(root, old.is_some(), want_all, self.patience, blocked);
        if want_all && all.is_none() {
            self.crowded.lock().unwrap_or_else(|e| e.into_inner()).insert(root.to_path_buf());
        }
        let Some(old) = old else { return Before { texts: None, all } };
        let texts = text.and_then(|listed| load(listed, &old, started + self.patience)).map(Arc::new);
        let folder = match &texts {
            Some(files) => Folder::Files(files.clone()),
            None => Folder::TooBig { looked: Instant::now(), cost: started.elapsed(), modified: modified_time(root) },
        };
        let mut folders = self.folders.lock().unwrap_or_else(|e| e.into_inner());
        folders.retain(|(r, _)| r != root);
        if folders.len() >= MAX_ROOTS {
            folders.remove(0);
        }
        folders.push((root.to_path_buf(), folder));
        Before { texts, all }
    }

    /// Klasörün bilinen içeriği. Büyük olduğu bilinen klasöre henüz yeniden bakılmayacaksa `None`.
    fn remembered(&self, root: &Path) -> Option<Arc<Files>> {
        match self.folders.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(r, _)| r == root) {
            Some((_, Folder::TooBig { looked, cost, modified: then })) => {
                let changed = *then != modified_time(root) && *cost < FIRST_SCAN / 2;
                (changed || looked.elapsed() >= *cost * RETRY_COST).then(Arc::default)
            }
            Some((_, Folder::Files(files))) => Some(files.clone()),
            None => Some(Arc::default()),
        }
    }
}

fn modified_time(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// Yalnız istenen listeleri çıkarır; ikisi de istenirse klasör bir kez gezilir.
fn list(root: &Path, want_text: bool, want_all: bool, patience: Duration, blocked: PathFilter) -> Listing {
    match (want_text, want_all) {
        (true, true) => list_once(root, MAX_FILES, MAX_LISTED, patience, blocked),
        (true, false) => Listing { text: text_files(root, MAX_FILES, Instant::now() + patience, blocked), all: None },
        (false, true) => Listing { text: None, all: folder_state(root, MAX_LISTED, FOLDER_STATE_BUDGET) },
        (false, false) => Listing::default(),
    }
}

impl Before {
    /// Komuttan sonra çağrılır: değişen ve silinen metin dosyalarının önceki hâlini `history` içine yazar. Geri
    /// alınabilir olanların yollarını ve klasördeki bütün değişiklikleri döner.
    pub fn after(self, root: &Path, turn: &str, history: &FileHistory, blocked: PathFilter) -> (Vec<PathBuf>, Vec<FileChange>) {
        let now = list(root, self.texts.is_some(), self.all.is_some(), FIRST_SCAN, blocked);
        let saved = self.texts.map(|texts| save_changed(&texts, now.text.unwrap_or_default(), turn, history)).unwrap_or_default();
        let changes = self.all.zip(now.all).map(|(before, after)| folder_changes(&before, &after)).unwrap_or_default();
        (saved, changes)
    }
}

fn save_changed(before: &Files, listed: Vec<(PathBuf, u64, SystemTime)>, turn: &str, history: &FileHistory) -> Vec<PathBuf> {
    let mut changed = Vec::new();
    // Klasörü bir kez listelemek her dosyayı tek tek sormaktan kat kat hızlıdır; listede olmayan (silinmiş
    // ya da artık yok sayılan) dosyaya ayrıca bakılır.
    let listed: HashMap<PathBuf, (u64, SystemTime)> = listed.into_iter().map(|(p, size, time)| (p, (size, time))).collect();
    for (path, seen) in before {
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

/// Listelenen dosyaların içeriği; değişmeyenler yeniden okunmaz.
fn load(listed: Vec<(PathBuf, u64, SystemTime)>, old: &Files, deadline: Instant) -> Option<Files> {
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
        let before = watch.before(&dir, open());
        fs::write(&a, "komut bozdu").unwrap();
        fs::remove_dir_all(dir.join("alt")).unwrap();
        fs::write(&secret, "başka").unwrap();
        let (changed, listed) = before.after(&dir, "tur", &history, open());
        assert!(listed.contains(&FileChange::Modified(a.clone())) && listed.contains(&FileChange::Deleted(b.clone())), "{listed:?}");
        assert_eq!(changed, [a.clone(), b.clone()]);
        assert!(history.undo_last_turn(&a).unwrap() && history.undo_last_turn(&b).unwrap());
        assert_eq!(fs::read_to_string(&a).unwrap(), format!("ilk {}", a.display()));
        assert_eq!(fs::read_to_string(&b).unwrap(), format!("ilk {}", b.display()), "silinen klasör de geri gelir");

        // Sonraki komut: değişmeyen dosya yeniden okunmaz, yeni hâl esas alınır.
        fs::write(&c, "elle").unwrap();
        let before = watch.before(&dir, open());
        fs::write(&c, "ikinci komut").unwrap();
        assert_eq!(before.after(&dir, "tur2", &history, open()).0, std::slice::from_ref(&c));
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
        let before = ShellWatch::default().before(&dir, open());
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
        let before = watch.before(&data, open());
        for i in 0..1_200 {
            fs::write(data.join(format!("u{i}.txt")), "b").unwrap();
        }
        let started = Instant::now();
        let (changed, _) = before.after(&data, "t2", &history, open());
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
        let a = watch.before(&dir, open());
        fs::write(&file, "A bozdu").unwrap();
        let b = watch.before(&dir, open());
        fs::write(&other, "B bozdu").unwrap();
        assert_eq!(b.after(&dir, "B", &history, open()).0, std::slice::from_ref(&other));
        a.after(&dir, "A", &history, open());
        assert_eq!(history.snapshot_count(&other), 1, "aynı değişiklik iki kez yazılmaz");
        assert!(history.undo_last_turn(&file).unwrap() && history.undo_last_turn(&other).unwrap());
        assert_eq!(fs::read_to_string(&file).unwrap() + &fs::read_to_string(&other).unwrap(), "ilkilk");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_huge_folder_is_skipped_cheaply_until_it_shrinks() {
        let dir = folder("buyuk");
        for i in 0..MAX_LISTED + 5 {
            fs::write(dir.join(format!("{i}.txt")), "x").unwrap();
        }
        let watch = ShellWatch::default();
        assert!(watch.before(&dir, open()).texts.is_none());
        let t = Instant::now();
        assert!(watch.before(&dir, open()).texts.is_none() && t.elapsed() < Duration::from_millis(20));
        for i in 10..MAX_LISTED + 5 {
            fs::remove_file(dir.join(format!("{i}.txt"))).unwrap();
        }
        // Yavaş diskte ilk gezme uzun sürdüyse bekleme de uzundur; sınama onu kısaltır.
        if let Some((_, Folder::TooBig { cost, .. })) = watch.folders.lock().unwrap().first_mut() {
            *cost = (*cost).min(FIRST_SCAN / 4);
        }
        assert!(watch.before(&dir, open()).texts.is_some(), "küçülen klasör yeniden izlenir");
        let _ = fs::remove_dir_all(&dir);
    }

    /// Tek gezme, iki ayrı gezmenin verdiğinin aynısını vermeli.
    #[test]
    fn one_walk_gives_both_lists_exactly() {
        let dir = folder("tek");
        let names = [
            "a.txt", "b.rs", "resim.png", "kutu.lock", ".env", ".gitignore", "gizli.txt", "iz.log", "alt/ığüş.txt", "alt/iz.log", "alt/c.exe", "logs/l.txt", "pkg/p.js",
            ".github/is.yml", ".gizli/x.txt", "node_modules/m.js", "target/t.txt", "yedekler/y.zip", "alt/out/o.txt", "alt/yedekler/derin/z.txt", ".ignore", "yok.tmp",
        ];
        let fill = |root: &Path| for name in names {
            let path = root.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, match name { ".gitignore" => "*.log\n", ".ignore" => "*.tmp\n", _ => name }).unwrap();
        };
        let (plain, repo) = (dir.join("duz"), dir.join("depo"));
        for root in [&plain, &repo, &repo.join("alt2")] {
            fill(root);
        }
        fs::create_dir_all(repo.join(".git").join("info")).unwrap();
        fs::write(repo.join(".git").join("info").join("exclude"), "pkg\n").unwrap();
        let blocked: PathFilter = Arc::new(|p: &Path| p.ends_with("gizli.txt") || p.ends_with("yedekler"));
        for root in [&plain, &repo, &repo.join("alt2"), &plain.join("alt")] {
            let one = list_once(root, 100, 100, Duration::from_secs(20), blocked.clone());
            let sorted = |mut v: Vec<(PathBuf, u64, SystemTime)>| { v.sort(); v };
            let text = text_files(root, 100, Instant::now() + Duration::from_secs(20), blocked.clone()).unwrap();
            assert_eq!(sorted(one.text.unwrap()), sorted(text), "{}", root.display());
            assert_eq!(one.all, folder_state(root, 100, Duration::from_secs(20)), "{}", root.display());
        }
        // Sınırı aşan liste yarım dönmez, öteki etkilenmez.
        let few = list_once(&repo, 3, 100, Duration::from_secs(20), blocked.clone());
        assert!(few.text.is_none() && few.all == folder_state(&repo, 100, Duration::from_secs(20)));
        let few = list_once(&repo, 100, 3, Duration::from_secs(20), blocked);
        assert!(few.text.is_some() && few.all.is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    /// `cargo test -p minus-tools walking_cost -- --ignored --nocapture`
    #[test]
    #[ignore = "ölçüm"]
    fn walking_cost_before_and_after() {
        let dir = folder("hiz");
        fs::create_dir_all(dir.join(".git")).unwrap();
        for i in 0..2_900 {
            let sub = dir.join(format!("k{}", i % 60));
            fs::create_dir_all(&sub).unwrap();
            fs::write(sub.join(format!("{i}.rs")), "fn a() {}\n").unwrap();
        }
        let long = Duration::from_secs(60);
        let best = |f: &dyn Fn()| (0..7).map(|_| { let t = Instant::now(); f(); t.elapsed() }).min().unwrap();
        let two = best(&|| { text_files(&dir, MAX_FILES, Instant::now() + long, open()).unwrap(); folder_state(&dir, MAX_LISTED, long).unwrap(); });
        let one = best(&|| { let l = list_once(&dir, MAX_FILES, MAX_LISTED, long, open()); assert!(l.text.is_some() && l.all.is_some()); });
        println!("2.900 dosya, bir bakış: iki gezme {two:?}, tek gezme {one:?}; komut başına iki bakış yapılır");
        let _ = fs::remove_dir_all(&dir);
    }
}
